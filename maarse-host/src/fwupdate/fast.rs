//! The fast firmware update over GFSK (`maarse_core::fastota`): the host tells
//! the target node to get ready (directly, or over the mesh as its
//! administrator), then feeds the blocks to the sender radio that sits next to
//! it, and watches the target come back with the new firmware.

use super::*;
use maarse_core::Address;
use maarse_core::companion::{FAST_NONE, OTA_APPLY};
use maarse_core::fastota;

const STOPPED: &str = "Stopped. The node keeps what it has and can continue later.";
const SENDER_TOO_OLD: &str = "The sending radio does not answer. Its firmware may be too old for the fast update.";

/// A short code for why a fast update failed, so the apps can say it in their
/// own words (empty: show the text as it is).
pub(super) fn reason(text: &str) -> &'static str {
    let has = |s: &str| text.contains(s);
    if has("not an administrator") {
        "not_admin"
    } else if has("airtime") {
        "budget"
    } else if has("different board") || has("cannot be updated over the air") {
        "board"
    } else if has("too old for the fast update") {
        "sender_old"
    } else if has("not newer") {
        "up_to_date"
    } else if has("went back") {
        "went_back"
    } else if text.starts_with("Stopped") {
        "stopped"
    } else if has("sending radio") {
        "sender"
    } else if has("with the new firmware") {
        "no_report"
    } else if has("does not answer") || has("Nothing heard") {
        "no_answer"
    } else {
        ""
    }
}

/// Data bytes per `FastOtaBlock`.
const PART: usize = 240;
/// Attempts before giving up; each one continues where the last one stopped.
const ATTEMPTS: u32 = 3;

#[cfg(not(test))]
const READY_WAIT: Duration = Duration::from_secs(120);
#[cfg(test)]
const READY_WAIT: Duration = Duration::from_secs(3);
/// A start command that got no answer is sent again. A node that restarted
/// since we last spoke cannot read the first one: it asks for a new encryption
/// session, and only a command sent after that reaches it.
#[cfg(not(test))]
const START_AGAIN: Duration = Duration::from_secs(25);
#[cfg(test)]
const START_AGAIN: Duration = Duration::from_millis(800);
/// What a node answers to a start command while it works on an earlier one.
const BUSY: &str = "An update is already running";
/// The sender reports at least once a second while it waits for the host and
/// at every finished block.
#[cfg(not(test))]
const SENDER_SILENT: Duration = Duration::from_secs(20);
#[cfg(test)]
const SENDER_SILENT: Duration = Duration::from_secs(15);
/// Both radios give up a silent session after 10 s; wait until they are back.
#[cfg(not(test))]
const RETRY_WAIT: Duration = Duration::from_secs(12);
#[cfg(test)]
const RETRY_WAIT: Duration = Duration::from_millis(100);

/// A node on the mesh reports by itself when it is up again (the first time
/// after about 5 s, then again for two minutes). Only when nothing has come
/// is it asked, first after `ASK_FIRST`.
#[cfg(not(test))]
const ASK_FIRST: Duration = Duration::from_secs(25);
#[cfg(test)]
const ASK_FIRST: Duration = Duration::from_millis(600);
#[cfg(not(test))]
const ASK_EVERY: Duration = Duration::from_secs(15);
#[cfg(test)]
const ASK_EVERY: Duration = Duration::from_millis(150);
/// A confirmation that got no answer is sent again after this long, then
/// after twice and three times as long (enough for a route over several hops).
#[cfg(not(test))]
const CONFIRM_AGAIN: Duration = Duration::from_secs(7);
#[cfg(test)]
const CONFIRM_AGAIN: Duration = Duration::from_millis(100);

/// Who an event comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum From {
    Link(u32),
    Node(Address),
}

static LISTEN: Mutex<Vec<(From, Sender<Event>)>> = Mutex::new(Vec::new());

fn listeners() -> MutexGuard<'static, Vec<(From, Sender<Event>)>> {
    LISTEN.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn deliver(from: From, ev: &Event) {
    // A node on the mesh answers a refused command ("not an administrator") with an error.
    let refused = matches!(from, From::Node(_)) && matches!(ev, Event::Error { .. });
    if refused || matches!(ev, Event::OtaState { .. } | Event::FastOta { .. }) {
        listeners().retain(|(f, tx)| *f != from || tx.send(ev.clone()).is_ok());
    }
}

/// What a job asks of the host's own node about a node on the mesh.
pub enum Remote {
    /// Send it this command, as its administrator.
    Command(Vec<u8>),
    /// It is about to restart and will have forgotten the encryption session.
    Restarting,
}
pub type RemoteFn = Arc<dyn Fn(Address, Remote) -> bool + Send + Sync>;
static REMOTE: Mutex<Option<RemoteFn>> = Mutex::new(None);

pub fn set_remote(f: RemoteFn) {
    *REMOTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// A radio we talk to in this job: how to command it and what it answers.
pub(super) struct Endpoint {
    send: Box<dyn Fn(Command) -> bool + Send>,
    rx: Receiver<Event>,
}

impl Endpoint {
    pub(super) fn new(from: From, send: Box<dyn Fn(Command) -> bool + Send>) -> Self {
        let (tx, rx) = channel();
        let mut l = listeners();
        l.retain(|(f, _)| *f != from);
        l.push((from, tx));
        Endpoint { send, rx }
    }

    fn command(&self, c: Command) -> Result<(), String> {
        if (self.send)(c) { Ok(()) } else { Err("The connection to the device was lost.".into()) }
    }
}

/// The image cut into the blocks that are sent, each with its check behind it.
pub(super) fn pack(image: &[u8]) -> Vec<Vec<u8>> {
    image.chunks(fastota::BLOCK).map(|c| [c, &fastota::check_bytes(c)].concat()).collect()
}

#[derive(Clone, Copy)]
pub(super) struct Radio {
    pub profile: u8,
    pub dbm: i8,
}

fn session_id() -> u16 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as u16).unwrap_or(1)
}

/// Gets the target ready and returns the first block it wants.
fn ready(target: &Endpoint, session: u16, radio: Radio, manifest: &[u8]) -> Result<u16, String> {
    while target.rx.try_recv().is_ok() {}
    let Radio { profile, dbm } = radio;
    let start = || target.command(Command::FastOtaStart { req: session, session, profile, dbm, flags: OTA_APPLY, manifest: text(manifest) });
    start()?;
    let until = Instant::now() + READY_WAIT;
    // When to send it again; never once the node says it is erasing for us.
    let mut again = Some(Instant::now() + START_AGAIN);
    let mut busy = false;
    loop {
        if STOP.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            return Err(if busy { BUSY } else { "The radio to be updated does not answer." }.into());
        };
        if again.is_some_and(|at| Instant::now() >= at) {
            start()?;
            again = Some(Instant::now() + START_AGAIN);
        }
        let Ok(ev) = target.rx.recv_timeout(left.min(Duration::from_millis(100))) else { continue };
        if let Event::Error { text, .. } = &ev {
            return Err(String::from_utf8_lossy(text).into_owned());
        }
        if let Event::OtaState { req, state, next, text, .. } = ev
            && req == session
        {
            match state {
                ota_state::FAST_READY => return Ok(next as u16),
                // The node works on an earlier start: our own (its answer is
                // on the way) or one that was held up on the mesh and reached
                // it late, which it gives up when nothing follows. Ask again.
                ota_state::ERROR if text.as_slice() == BUSY.as_bytes() => (busy, again) = (true, Some(Instant::now() + START_AGAIN)),
                ota_state::ERROR | ota_state::UNSUPPORTED => return Err(String::from_utf8_lossy(&text).into_owned()),
                ota_state::FAST_ERASING => again = None,
                _ => {}
            }
        }
    }
}

/// Feeds the sender radio until it reports the end. `Err` carries its words.
fn feed(sender: &Endpoint, session: u16, blocks: &[Vec<u8>], progress: &dyn Fn(u16)) -> Result<(u32, u32), String> {
    // The block and offset sent last, and when.
    let mut last: Option<(u16, u16, Instant)> = None;
    // Only reports of this session count as a sign of life: the radio also answers
    // the status questions of an open firmware page.
    let mut heard = Instant::now();
    let mut started = false;
    loop {
        if STOP.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let silent = || if started { "The sending radio does not answer.".to_string() } else { SENDER_TOO_OLD.to_string() };
        let left = SENDER_SILENT.checked_sub(heard.elapsed()).ok_or_else(silent)?;
        let ev = sender.rx.recv_timeout(left.min(Duration::from_millis(500)));
        let Ok(Event::FastOta { req, state, block, want, have, sent, again, text: msg, .. }) = ev else { continue };
        if req != session {
            continue;
        }
        (heard, started) = (Instant::now(), true);
        match state {
            ota_state::FAST_DONE => return Ok((sent, again)),
            ota_state::FAST_SENDING => {}
            _ => return Err(String::from_utf8_lossy(&msg).into_owned()),
        }
        progress(block);
        let Some(data) = blocks.get(want as usize).filter(|_| want != FAST_NONE) else { continue };
        // The same request again at once is only an echo of what is on its way.
        if last.is_some_and(|(b, h, t)| b == want && h == have && t.elapsed() < Duration::from_millis(700)) {
            continue;
        }
        last = Some((want, have, Instant::now()));
        let mut at = have as usize;
        while at < data.len() {
            let end = (at + PART).min(data.len());
            sender.command(Command::FastOtaBlock { session, block: want, offset: at as u16, len: data.len() as u16, data: text(&data[at..end]) })?;
            at = end;
        }
    }
}

/// The whole transfer, with further attempts if the radio link breaks off.
/// Returns the seconds of the sending sessions.
pub(super) fn transfer(target: &Endpoint, sender: &Endpoint, manifest: &[u8], blocks: &[Vec<u8>], radio: Radio, progress: &dyn Fn(u16, &str)) -> Result<f32, String> {
    let mut on_air = 0.0;
    let mut error = String::new();
    for attempt in 1..=ATTEMPTS {
        if attempt > 1 {
            std::thread::sleep(RETRY_WAIT);
        }
        let session = session_id();
        progress(0, "Preparing the radio to be updated");
        let asked = Instant::now();
        let first = ready(target, session, radio, manifest)?;
        eprintln!("[fw] fast: ready after {:.1} s (checked and erased)", asked.elapsed().as_secs_f32());
        let wire: usize = blocks.iter().skip(first as usize).map(Vec::len).sum();
        while sender.rx.try_recv().is_ok() {}
        sender.command(Command::FastOtaSend {
            req: session,
            session,
            profile: radio.profile,
            dbm: radio.dbm,
            blocks: blocks.len() as u16,
            wire_bytes: wire as u32,
        })?;
        let started = Instant::now();
        let fed = feed(sender, session, blocks, &|b| progress(b, "Sending over the fast link"));
        let secs = started.elapsed().as_secs_f32();
        on_air += secs;
        match fed {
            Ok((sent, again)) => {
                eprintln!("[fw] fast: {wire} bytes, {sent} frames ({again} again) in {secs:.1} s, attempt {attempt}");
                return Ok(on_air);
            }
            Err(e) => {
                eprintln!("[fw] fast: attempt {attempt} failed after {secs:.1} s: {e}");
                // Trying again cannot help with these.
                if e.contains("airtime") || STOP.load(Ordering::Relaxed) {
                    return Err(e);
                }
                error = e;
            }
        }
    }
    Err(error)
}

/// Waits for a node reached over the mesh to run `version`, and keeps it. It
/// is confirmed as soon as it says it runs it, and again until it answers; a
/// node that is never reached goes back to its old firmware by itself.
fn await_remote(target: &Endpoint, version: u32) -> Result<String, String> {
    let started = Instant::now();
    let deadline = started + RESTART_WAIT;
    let mut confirms = 0u32;
    let mut next = started + ASK_FIRST;
    while Instant::now() < deadline && !STOP.load(Ordering::Relaxed) {
        if Instant::now() >= next {
            if confirms == 0 {
                target.command(Command::OtaStatus)?;
                next = Instant::now() + ASK_EVERY;
            } else {
                target.command(Command::OtaConfirm { req: 0, keep: true })?;
                confirms += 1;
                next = Instant::now() + CONFIRM_AGAIN * confirms.min(3);
            }
        }
        let wait = next.saturating_duration_since(Instant::now()).min(Duration::from_millis(500));
        let Ok(Event::OtaState { state, current, .. }) = target.rx.recv_timeout(wait) else { continue };
        eprintln!("[fw] fast: the node says state {state}, running {}, {:.1} s after the last data ({confirms} confirmations sent)", ver(current), started.elapsed().as_secs_f32());
        match state {
            ota_state::ROLLED_BACK => return Err("The new firmware did not start properly, so the radio went back to the previous version.".into()),
            ota_state::TRIAL if current == version && confirms == 0 => {
                target.command(Command::OtaConfirm { req: 0, keep: true })?;
                confirms = 1;
                next = Instant::now() + CONFIRM_AGAIN;
            }
            ota_state::IDLE if current == version => return Ok("The radio runs the new firmware.".into()),
            _ => {}
        }
    }
    Err("The radio did not answer with the new firmware. Look at its state before trying again.".into())
}

/// What to update: a radio on one of our links, or a node on the mesh.
pub enum Target {
    Link(u32),
    /// The address and the board name (a mesh node does not tell its board).
    Node(Address, u16),
}

fn link(id: u32) -> Result<(String, SendFn, u16, Option<Ota>), String> {
    let d = devs();
    let dev = d.iter().find(|d| d.id == id).ok_or("That device is not connected any more.")?;
    Ok((dev.name.clone(), dev.send.clone(), dev.board, dev.last.clone()))
}

fn endpoint(id: u32, send: SendFn) -> Endpoint {
    Endpoint::new(From::Link(id), Box::new(move |c| send(c.encode().to_vec())))
}

/// Starts a fast update of `target` through the radio on link `sender`.
pub fn start_fast(sender: u32, target: Target, source: &str, profile: u8, dbm: i8) -> Result<String, String> {
    if store().job.as_ref().is_some_and(|j| j.state == "running") {
        return Err("Another update is running.".into());
    }
    if fastota::Profile::get(profile).is_none() {
        return Err("Unknown radio profile.".into());
    }
    let (_, send, _, _) = link(sender)?;
    let sending = endpoint(sender, send);
    // The target: its board, a name for the person, and how to reach it.
    let mut restarting: Option<Box<dyn Fn() + Send>> = None;
    let (board, name, job_id, receiving, local_name, current) = match target {
        Target::Link(id) => {
            if id == sender {
                return Err("A radio cannot update itself over the air.".into());
            }
            let (name, send, board, last) = link(id)?;
            let current = last.map_or(0, |l| l.current);
            (board, name.clone(), id, endpoint(id, send), Some(name), current)
        }
        Target::Node(address, board) => {
            let remote = REMOTE.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("This program cannot reach nodes over the mesh.")?;
            let tell = remote.clone();
            restarting = Some(Box::new(move || {
                tell(address, Remote::Restarting);
            }));
            let e = Endpoint::new(From::Node(address), Box::new(move |c| remote(address, Remote::Command(c.encode()[2..].to_vec()))));
            (board, address.to_string(), sender, e, None, 0)
        }
    };
    if board == 0 {
        return Err("The board of the radio to be updated is not known.".into());
    }
    if source != "local" && find("github", board).is_none() {
        check_now()?;
    }
    let from = if source == "local" { "local" } else { "github" };
    let img = find(from, board).ok_or_else(|| format!("No firmware for {} found.", ota::board::name(board)))?;
    if current != 0 && img.manifest.version <= current {
        return Err(format!("Already up to date (running {}, offered {}).", ver(current), ver(img.manifest.version)));
    }
    let path = match img.image {
        Some(p) => p,
        None if source == "local" => return Err("The image file for that manifest has not been uploaded.".into()),
        None => fetch_image(&img.manifest)?,
    };
    let image = std::fs::read(&path).map_err(|e| e.to_string())?;
    if image.len() != img.manifest.size as usize || ota::sha256(&image) != img.manifest.sha256 {
        return Err("The image does not match its manifest.".into());
    }
    let version = img.manifest.version;
    let manifest = img.manifest_bytes;
    STOP.store(false, Ordering::Relaxed);
    GO_BACK.store(false, Ordering::Relaxed);
    let node = if local_name.is_none() { name.clone() } else { String::new() };
    store().job = Some(Job { fast: true, node, id: job_id, name: name.clone(), state: "running", sent: 0, total: image.len() as u32, version, text: "Starting".into(), started: now(), trial_left: 0 });
    std::thread::Builder::new()
        .name("firmware-fast".into())
        .spawn(move || {
            let pressed = Instant::now();
            let blocks = pack(&image);
            let unit = fastota::BLOCK;
            let progress = |block: u16, what: &str| {
                set_job(|j| {
                    j.sent = (block as usize * unit).min(j.total as usize) as u32;
                    j.text = what.into();
                });
            };
            let mut result = transfer(&receiving, &sending, &manifest, &blocks, Radio { profile, dbm }, &progress).and_then(|secs| {
                set_job(|j| {
                    j.sent = j.total;
                    j.text = "Restarting the radio".into();
                });
                if let Some(restarting) = &restarting {
                    restarting();
                }
                let done = match &local_name {
                    Some(n) => await_restart(n, version),
                    None => await_remote(&receiving, version),
                };
                done.map(|t| {
                    eprintln!("[fw] fast: on the air {secs:.1} s, {:.1} s from start to the new firmware kept", pressed.elapsed().as_secs_f32());
                    format!("{t} Sent in {secs:.0} s.")
                })
            });
            if let Err(e) = &mut result
                && e.is_empty()
            {
                *e = "The radio refused the update.".into();
            }
            set_job(|j| match result {
                Ok(t) => {
                    j.state = "done";
                    j.text = t;
                    j.sent = j.total;
                }
                Err(t) => {
                    j.state = "error";
                    j.text = t;
                }
            });
        })
        .map_err(|e| e.to_string())?;
    Ok(format!("Updating {name} to {} over the fast link.", ver(version)))
}

#[cfg(test)]
mod tests;
