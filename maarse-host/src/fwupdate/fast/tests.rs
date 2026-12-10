//! The host's part against a simulated sender and target radio. The two run the
//! real session loops of `maarse_core::fastota` over a lossy link; the target
//! writes through the real signed-image receiver.

use super::*;
use maarse_core::companion::FrameDecoder;
use maarse_core::fastota::{End, Link, LinkError, MAX_FRAME, Source, Store, Stored};
use maarse_crypto::ota::{Policy, Receiver as Image, Staging, State};
use std::sync::mpsc::{Receiver as Rx, Sender as Tx};

struct Flash(Vec<u8>, Vec<u8>);

impl Staging for Flash {
    fn erase_block(&mut self, o: u32) -> Result<(), ()> {
        self.0[o as usize..(o + ota::BLOCK) as usize].fill(0xff);
        Ok(())
    }
    fn write(&mut self, o: u32, d: &[u8]) -> Result<(), ()> {
        self.0[o as usize..o as usize + d.len()].copy_from_slice(d);
        Ok(())
    }
    fn read(&mut self, o: u32, b: &mut [u8]) -> Result<(), ()> {
        b.copy_from_slice(&self.0[o as usize..o as usize + b.len()]);
        Ok(())
    }
    fn erase_meta(&mut self) -> Result<(), ()> {
        self.1.fill(0xff);
        Ok(())
    }
    fn write_meta(&mut self, o: u32, d: &[u8]) -> Result<(), ()> {
        self.1[o as usize..o as usize + d.len()].copy_from_slice(d);
        Ok(())
    }
    fn read_meta(&mut self, o: u32, b: &mut [u8]) -> Result<(), ()> {
        b.copy_from_slice(&self.1[o as usize..o as usize + b.len()]);
        Ok(())
    }
}

/// A radio link that loses `percent` of the frames and can go dead.
struct Air {
    tx: Tx<Vec<u8>>,
    rx: Rx<Vec<u8>>,
    percent: u32,
    seed: u32,
    /// Frames until the link goes dead for good.
    dies_after: u32,
    start: Instant,
}

impl Link for Air {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    async fn send(&mut self, frame: &[u8]) -> Result<(), LinkError> {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.dies_after = self.dies_after.saturating_sub(1);
        if self.dies_after > 0 && self.seed % 100 >= self.percent {
            let _ = self.tx.send(frame.to_vec());
        }
        Ok(())
    }
    async fn recv(&mut self, buf: &mut [u8; MAX_FRAME], timeout_ms: u32) -> Option<usize> {
        let f = self.rx.recv_timeout(Duration::from_millis(timeout_ms as u64)).ok()?;
        buf[..f.len()].copy_from_slice(&f);
        Some(f.len())
    }
}

fn run<T>(f: impl std::future::Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

struct Node {
    image: Image,
    flash: Flash,
}

struct Writer {
    node: Arc<Mutex<Node>>,
    buf: Vec<u8>,
}

impl Store for Writer {
    fn buffer(&mut self) -> &mut [u8] {
        &mut self.buf
    }
    async fn store(&mut self, block: u16, len: usize) -> Stored {
        let mut node = self.node.lock().unwrap();
        let node = &mut *node;
        let skip = node.image.next as usize - block as usize * fastota::BLOCK;
        let Some(data) = fastota::open(&self.buf[..len]) else { return Stored::Again };
        match node.image.chunk(&mut node.flash, node.image.next, &data[skip..]) {
            Ok(_) => Stored::Done,
            Err(_) => Stored::Failed,
        }
    }
}

/// The host's blocks as the sender radio gets them, one at a time.
struct Cable {
    events: Tx<Event>,
    commands: Rx<Command>,
    session: u16,
    blocks: u16,
    have: Vec<u8>,
    /// The block in `have`: the radio keeps it until the target is past it.
    held: Option<u16>,
}

impl Cable {
    fn report(&self, state: u8, block: u16, want: u16, msg: &str) {
        let _ = self.events.send(Event::FastOta { req: self.session, state, block, blocks: self.blocks, want, have: 0, sent: 0, again: 0, text: text(msg.as_bytes()) });
    }
}

impl Source for Cable {
    async fn block(&mut self, block: u16) -> Option<&[u8]> {
        if self.held == Some(block) {
            return Some(&self.have);
        }
        self.held = None;
        self.have.clear();
        self.report(ota_state::FAST_SENDING, block, block, "");
        loop {
            let Command::FastOtaBlock { block: b, offset, len, data, .. } = self.commands.recv_timeout(Duration::from_secs(5)).ok()? else { continue };
            if b != block || offset as usize != self.have.len() {
                continue;
            }
            self.have.extend_from_slice(&data);
            if self.have.len() == len as usize {
                self.held = Some(block);
                return Some(&self.have);
            }
        }
    }
    fn progress(&mut self, block: u16, _sent: u32, _again: u32) {
        self.report(ota_state::FAST_SENDING, block, FAST_NONE, "");
    }
}

struct Sim {
    target: Endpoint,
    sender: Endpoint,
    node: Arc<Mutex<Node>>,
    /// Blocks the target already had at each start.
    starts: Arc<Mutex<Vec<u16>>>,
}

/// Two radios; the first session's link dies after `dies_after` frames.
fn sim(board: u16, size: usize, percent: u32, dies_after: u32) -> Sim {
    let node = Arc::new(Mutex::new(Node { image: Image::new(), flash: Flash(vec![0xff; size.next_multiple_of(4096)], vec![0xff; 4096]) }));
    let starts = Arc::new(Mutex::new(Vec::new()));
    // The radio link of the next session, made by the target at each start.
    let next: Arc<Mutex<Option<(Tx<Vec<u8>>, Rx<Vec<u8>>)>>> = Arc::new(Mutex::new(None));
    let (target_tx, target_rx) = channel::<Event>();
    let (sender_tx, sender_rx) = channel::<Event>();
    let (blocks_tx, blocks_rx) = channel::<Command>();
    let blocks_rx = Arc::new(Mutex::new(Some(blocks_rx)));

    let (n, s, link) = (node.clone(), starts.clone(), next.clone());
    let attempts = std::sync::atomic::AtomicU32::new(0);
    let target_send = move |c: Command| {
        let Command::FastOtaStart { req, session, manifest, .. } = c else { return true };
        let m = Manifest::parse(&manifest).unwrap();
        let policy = Policy { public_key: ota::dev_public_key(), board, current_version: 1, capacity: 1 << 22 };
        let first = {
            let mut node = n.lock().unwrap();
            let node = &mut *node;
            node.image.begin(&mut node.flash, m, &policy, false).unwrap();
            while !node.image.erase_ahead(&mut node.flash).unwrap() {}
            (node.image.next as usize / fastota::BLOCK) as u16
        };
        s.lock().unwrap().push(first);
        let (to_target, from_sender) = channel();
        let (to_sender, from_target) = channel();
        *link.lock().unwrap() = Some((to_target, from_target));
        let attempt = attempts.fetch_add(1, Ordering::Relaxed);
        let n = n.clone();
        std::thread::spawn(move || {
            let mut air = Air { tx: to_sender, rx: from_sender, percent, seed: 7 + attempt, dies_after: if attempt == 0 { dies_after } else { u32::MAX }, start: Instant::now() };
            let mut store = Writer { node: n, buf: vec![0; fastota::WIRE] };
            run(fastota::receive(&mut air, &mut store, session, (m.size as usize).div_ceil(fastota::BLOCK) as u16, first));
        });
        let _ = target_tx.send(Event::OtaState { req, state: ota_state::FAST_READY, next: first as u32, size: m.size, version: m.version, current: 1, text: text(b"") });
        true
    };

    let sender_send = move |c: Command| {
        let Command::FastOtaSend { session, blocks, .. } = c else { return blocks_tx.send(c).is_ok() };
        let (tx, rx) = next.lock().unwrap().take().unwrap();
        let commands = blocks_rx.lock().unwrap().take().unwrap();
        let (events, back) = (sender_tx.clone(), blocks_rx.clone());
        std::thread::spawn(move || {
            let mut air = Air { tx, rx, percent, seed: 99, dies_after: u32::MAX, start: Instant::now() };
            let mut cable = Cable { events, commands, session, blocks, have: Vec::new(), held: None };
            let end = run(fastota::send(&mut air, &mut cable, session, blocks));
            *back.lock().unwrap() = Some(cable.commands);
            let (state, msg) = if end == End::Done { (ota_state::FAST_DONE, "") } else { (ota_state::ERROR, "Nothing heard from the other radio") };
            let _ = cable.events.send(Event::FastOta { req: session, state, block: 0, blocks, want: FAST_NONE, have: 0, sent: 0, again: 0, text: text(msg.as_bytes()) });
        });
        true
    };

    Sim {
        target: Endpoint { send: Box::new(target_send), rx: target_rx },
        sender: Endpoint { send: Box::new(sender_send), rx: sender_rx },
        node,
        starts,
    }
}

fn image(size: usize) -> Vec<u8> {
    (0..size).map(|i| ((i / 7) * (i / 977 + 1)) as u8).collect()
}

fn check(board: u16, size: usize, percent: u32, dies_after: u32) -> Vec<u16> {
    let image = image(size);
    let manifest = Manifest::sign(&ota::dev_signing_key(), board, 2, &image).to_bytes();
    let s = sim(board, size, percent, dies_after);
    let blocks = pack(&image);
    transfer(&s.target, &s.sender, &manifest, &blocks, Radio { profile: 0, dbm: 0 }, &|_, _| {}).unwrap();
    let node = s.node.lock().unwrap();
    assert_eq!(node.image.state, State::Verified);
    assert_eq!(node.flash.0[..image.len()], image[..]);
    s.starts.lock().unwrap().clone()
}

#[test]
fn an_image_arrives_whole_over_a_lossy_link() {
    assert_eq!(check(ota::board::HELTEC_V4, 100_001, 10, u32::MAX), [0]);
}

#[test]
fn a_broken_session_continues_where_it_stopped() {
    // The link dies after about half the blocks of an nRF image: the second
    // attempt starts further on.
    let starts = check(ota::board::XIAO_NRF52840, 60_000, 0, 10);
    assert_eq!(starts.len(), 2);
    assert!(starts[1] > 0, "{starts:?}");
}

#[test]
fn a_refusing_target_ends_the_job() {
    let (tx, rx) = channel();
    let target = Endpoint {
        send: Box::new(move |c| {
            if let Command::FastOtaStart { req, .. } = c {
                let _ = tx.send(Event::OtaState { req, state: ota_state::ERROR, next: 0, size: 0, version: 0, current: 0, text: text(b"The firmware is for a different board") });
            }
            true
        }),
        rx,
    };
    let sender = Endpoint { send: Box::new(|_| panic!("the sender must not start")), rx: channel().1 };
    let r = transfer(&target, &sender, &[0; 112], &[vec![0; 100]], Radio { profile: 0, dbm: 0 }, &|_, _| {});
    assert_eq!(r.unwrap_err(), "The firmware is for a different board");
}

#[test]
fn replies_reach_the_job_that_listens() {
    let e = Endpoint::new(From::Link(4_000_000), Box::new(|_| true));
    let ev = Event::FastOta { req: 3, state: ota_state::FAST_DONE, block: 1, blocks: 1, want: FAST_NONE, have: 0, sent: 5, again: 0, text: text(b"") };
    let mut dec = FrameDecoder::new();
    dec.push(&ev.encode());
    crate::fwupdate::on_frame(4_000_000, &dec.next_frame().unwrap());
    assert_eq!(e.rx.try_recv().unwrap(), ev);
}

#[test]
fn a_node_that_does_not_know_us_ends_the_job_at_once_with_a_reason() {
    let node = maarse_core::Address([0x77; 16]);
    let target = Endpoint::new(From::Node(node), Box::new(move |_| {
        let deny = Event::Error { req: 0, code: 1, text: text(b"You are not an administrator of this node") };
        let mut dec = FrameDecoder::new();
        dec.push(&deny.encode());
        crate::fwupdate::on_remote(node, &dec.next_frame().unwrap());
        true
    }));
    let sender = Endpoint { send: Box::new(|_| panic!("the sender must not start")), rx: channel().1 };
    let r = transfer(&target, &sender, &[0; 112], &[vec![0; 100]], Radio { profile: 0, dbm: 0 }, &|_, _| {});
    assert_eq!(reason(&r.unwrap_err()), "not_admin");
}

#[test]
fn a_sender_that_only_answers_status_questions_is_too_old() {
    let (tx, rx) = channel();
    let sender = Endpoint { send: Box::new(|_| true), rx };
    let chatter = std::thread::spawn(move || {
        let state = Event::OtaState { req: 0, state: ota_state::IDLE, next: 0, size: 0, version: 0, current: 1, text: text(b"") };
        while tx.send(state.clone()).is_ok() {
            std::thread::sleep(Duration::from_millis(200));
        }
    });
    let e = feed(&sender, 7, &[vec![0; 10]], &|_| {}).unwrap_err();
    assert_eq!(reason(&e), "sender_old");
    drop(sender);
    chatter.join().unwrap();
}

#[test]
fn failure_texts_have_reasons() {
    for (words, code) in [
        ("Not enough airtime left this hour (duty cycle)", "budget"),
        ("The firmware is for a different board", "board"),
        ("The radio to be updated does not answer.", "no_answer"),
        ("The radio did not answer with the new firmware. Look at its state before trying again.", "no_report"),
        ("The new firmware did not start properly, so the radio went back to the previous version.", "went_back"),
        ("The sending radio does not answer.", "sender"),
        ("Stopped. The node keeps what it has and can continue later.", "stopped"),
        ("Flash error", ""),
    ] {
        assert_eq!(reason(words), code, "{words}");
    }
}

// ---------- after the restart of a node on the mesh ----------

const NEW: u32 = 2;

fn node_state(state: u8, current: u32) -> Event {
    Event::OtaState { req: 0, state, next: 0, size: 0, version: 0, current, text: text(b"") }
}

/// A restarted node. `answer` is called for each command (`true`: a
/// confirmation; counted per kind from 1) and gives what comes back. Returns
/// the endpoint, a way to send reports unasked, and the commands the host sent.
fn restarted(answer: impl Fn(bool, usize) -> Option<Event> + Send + 'static) -> (Endpoint, Tx<Event>, Arc<Mutex<Vec<bool>>>) {
    let (tx, rx) = channel();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let (log, reply) = (sent.clone(), tx.clone());
    let send = move |c: Command| {
        let confirm = match c {
            Command::OtaStatus => false,
            Command::OtaConfirm { keep: true, .. } => true,
            other => panic!("{other:?}"),
        };
        let mut log = log.lock().unwrap();
        log.push(confirm);
        if let Some(ev) = answer(confirm, log.iter().filter(|&&c| c == confirm).count()) {
            let _ = reply.send(ev);
        }
        true
    };
    (Endpoint { send: Box::new(send), rx }, tx, sent)
}

fn confirmed() -> Option<Event> {
    Some(node_state(ota_state::IDLE, NEW))
}

#[test]
fn a_report_is_confirmed_at_once_without_asking() {
    let (target, report, sent) = restarted(|confirm, _| confirm.then(confirmed).flatten());
    report.send(node_state(ota_state::TRIAL, NEW)).unwrap();
    let started = Instant::now();
    assert!(await_remote(&target, NEW).is_ok());
    assert!(started.elapsed() < ASK_FIRST, "{:?}", started.elapsed());
    assert_eq!(*sent.lock().unwrap(), [true]);
}

#[test]
fn a_lost_report_is_found_by_asking() {
    let (target, _report, sent) = restarted(|confirm, n| match confirm {
        true => confirmed(),
        // The first question gets no answer either.
        false => (n > 1).then(|| node_state(ota_state::TRIAL, NEW)),
    });
    assert!(await_remote(&target, NEW).is_ok());
    assert_eq!(*sent.lock().unwrap(), [false, false, true]);
}

#[test]
fn a_lost_confirmation_is_sent_again() {
    let (target, report, sent) = restarted(|confirm, n| (confirm && n > 2).then(confirmed).flatten());
    report.send(node_state(ota_state::TRIAL, NEW)).unwrap();
    // A second report while the confirmation is on its way changes nothing.
    report.send(node_state(ota_state::TRIAL, NEW)).unwrap();
    assert!(await_remote(&target, NEW).is_ok());
    assert_eq!(*sent.lock().unwrap(), [true, true, true]);
}

#[test]
fn a_node_that_went_back_says_so() {
    let (target, report, sent) = restarted(|_, _| None);
    report.send(node_state(ota_state::ROLLED_BACK, 1)).unwrap();
    assert_eq!(reason(&await_remote(&target, NEW).unwrap_err()), "went_back");
    assert!(sent.lock().unwrap().is_empty());
}

#[test]
fn a_node_that_never_answers_is_not_reported_updated() {
    let (target, _report, sent) = restarted(|_, _| None);
    assert_eq!(reason(&await_remote(&target, NEW).unwrap_err()), "no_report");
    assert!(sent.lock().unwrap().iter().all(|&confirm| !confirm));
}

/// A target that answers the n-th start command with `answer(n, session)`.
/// Returns what `ready` made of it and how many commands were sent.
fn starting(answer: impl Fn(usize, u16) -> Vec<Event> + Send + 'static) -> (Result<u16, String>, usize) {
    let (tx, rx) = channel();
    let sent = Arc::new(Mutex::new(0));
    let count = sent.clone();
    let send = move |c: Command| {
        let Command::FastOtaStart { session, .. } = c else { return true };
        let mut n = count.lock().unwrap();
        *n += 1;
        for ev in answer(*n, session) {
            let _ = tx.send(ev);
        }
        true
    };
    let target = Endpoint { send: Box::new(send), rx };
    let got = ready(&target, 7, Radio { profile: 0, dbm: 0 }, b"m");
    let n = *sent.lock().unwrap();
    (got, n)
}

fn start_state(req: u16, state: u8, next: u32, msg: &str) -> Event {
    Event::OtaState { req, state, next, size: 0, version: 0, current: 0, text: text(msg.as_bytes()) }
}

#[test]
fn an_unanswered_start_is_sent_again() {
    // The node restarted: it cannot read the first one.
    let (got, sent) = starting(|n, s| if n == 1 { vec![] } else { vec![start_state(s, ota_state::FAST_READY, 3, "")] });
    assert_eq!((got, sent), (Ok(3), 2));
}

#[test]
fn a_repeat_to_a_node_still_erasing_does_not_end_the_job() {
    let (got, sent) = starting(|n, s| match n {
        1 => vec![],
        _ => vec![start_state(s, ota_state::ERROR, 0, BUSY), start_state(s, ota_state::FAST_READY, 0, "")],
    });
    assert_eq!((got, sent), (Ok(0), 2));
}

#[test]
fn a_start_that_was_heard_is_not_repeated() {
    let (got, sent) = starting(|_, s| vec![start_state(s, ota_state::FAST_ERASING, 0, "Erasing")]);
    assert_eq!(sent, 1);
    assert_eq!(got.unwrap_err(), "The radio to be updated does not answer.");
}

#[test]
fn a_node_busy_with_a_late_start_is_asked_again() {
    let (got, sent) = starting(|n, s| match n {
        1 => vec![start_state(s, ota_state::ERROR, 0, BUSY)],
        _ => vec![start_state(s, ota_state::FAST_READY, 4, "")],
    });
    assert_eq!((got, sent), (Ok(4), 2));
}

#[test]
fn a_node_busy_with_another_update_is_reported() {
    // Only after the whole wait, whether the first command or a repeat got through.
    let (got, sent) = starting(|_, s| vec![start_state(s, ota_state::ERROR, 0, BUSY)]);
    assert_eq!(got, Err(BUSY.to_string()));
    assert!(sent > 1, "{sent}");
    let (got, _) = starting(|n, s| if n == 1 { vec![] } else { vec![start_state(s, ota_state::ERROR, 0, BUSY)] });
    assert_eq!(got, Err(BUSY.to_string()));
}
