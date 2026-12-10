//! The radio half of the fast firmware update: the SX126x in GFSK and the two
//! session loops of `maarse_core::fastota`, run by the radio task. The node
//! task owns flash and the host links; blocks travel between the two as whole
//! buffers ([`FAST_UP`] and [`FAST_DOWN`]).
//!
//! lora-phy only does LoRa, so GFSK uses raw SX126x commands (the vendored
//! `raw` feature). `LoRa::init` afterwards gives lora-phy its chip back.

use crate::health;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex as M;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, with_timeout};
use lora_phy::mod_params::RadioError;
use lora_phy::mod_traits::InterfaceVariant;
use lora_phy::sx126x::{Sx126x, Sx126xVariant};
use maarse_core::duty::DutyCycle;
use maarse_core::fastota::{self, End, Link, LinkError, MAX_FRAME, Profile, Source, Store, Stored};

/// How long the sender waits for the host to deliver a block.
const HOST_WAIT: Duration = Duration::from_secs(8);

/// A session buffer (see `OtaPort::fast_buffer`).
pub type Buf = &'static mut [u8];

/// Node to radio: switch to GFSK and run a session.
pub enum Job {
    Receive { session: u16, profile: u8, dbm: i8, blocks: u16, first: u16, buf: Buf },
    Send { session: u16, profile: u8, dbm: i8, blocks: u16, wire_bytes: u32 },
}

/// Radio to node.
pub enum Up {
    /// Receiver: a block is complete; answered with [`Down::Stored`].
    Store { block: u16, len: usize, buf: Buf },
    /// Sender: done with this buffer.
    Free(Buf),
    /// Sender: send me this block; answered with [`Down::Block`].
    Need(u16),
    Progress { block: u16, sent: u32, again: u32 },
    /// The session is over and the radio is back on LoRa.
    Ended { end: End, buf: Option<Buf> },
}

/// Node to radio.
pub enum Down {
    Stored { result: Stored, buf: Buf },
    Block { block: u16, len: usize, buf: Buf },
}

pub static FAST_JOB: Signal<M, Job> = Signal::new();
pub static FAST_UP: Channel<M, Up, 4> = Channel::new();
pub static FAST_DOWN: Channel<M, Down, 2> = Channel::new();

/// Raw command access to the radio chip.
#[allow(async_fn_in_trait)]
pub trait RawRadio {
    async fn write(&mut self, cmd: &[u8]) -> Result<(), RadioError>;
    async fn write_payload(&mut self, cmd: &[u8], payload: &[u8]) -> Result<(), RadioError>;
    async fn read(&mut self, cmd: &[u8], out: &mut [u8]) -> Result<(), RadioError>;
    /// 0 = off, 1 = receive, 2 = transmit.
    async fn rf_switch(&mut self, mode: u8) -> Result<(), RadioError>;
    async fn wait_irq(&mut self) -> Result<(), RadioError>;
}

impl<SPI, IV, C> RawRadio for Sx126x<SPI, IV, C>
where
    SPI: embedded_hal_async::spi::SpiDevice<u8>,
    IV: InterfaceVariant,
    C: Sx126xVariant,
{
    async fn write(&mut self, cmd: &[u8]) -> Result<(), RadioError> {
        self.raw_write(cmd).await
    }
    async fn write_payload(&mut self, cmd: &[u8], payload: &[u8]) -> Result<(), RadioError> {
        self.raw_write_payload(cmd, payload).await
    }
    async fn read(&mut self, cmd: &[u8], out: &mut [u8]) -> Result<(), RadioError> {
        self.raw_read(cmd, out).await.map(|_| ())
    }
    async fn rf_switch(&mut self, mode: u8) -> Result<(), RadioError> {
        self.raw_rf_switch(mode).await
    }
    async fn wait_irq(&mut self) -> Result<(), RadioError> {
        self.raw_wait_irq().await
    }
}

const FXTAL: u64 = 32_000_000;
const IRQ_TX_DONE: u16 = 0x0001;
const IRQ_RX_DONE: u16 = 0x0002;
const IRQ_CRC_ERR: u16 = 0x0040;

/// SetPacketParams: preamble, 16 bit detector, 32 bit sync word, variable
/// length, `len` bytes (the length sent, or the longest accepted), CRC, whitening.
fn packet_params(p: &Profile, len: u8) -> [u8; 10] {
    let [hi, lo] = p.preamble_bits.to_be_bytes();
    [0x8C, hi, lo, 0x05, 32, 0x00, 0x01, len, 0x02, 0x01]
}

/// Puts the chip into GFSK. It must have been through `LoRa::init` (TCXO,
/// regulator and the DIO2 RF switch are set there).
async fn setup<R: RawRadio>(r: &mut R, p: &Profile, dbm: i8) -> Result<(), RadioError> {
    let br = (32 * FXTAL / p.bitrate as u64) as u32;
    let fdev = (((p.fdev_hz as u64) << 25) / FXTAL) as u32;
    let freq = (((fastota::FREQ_HZ as u64) << 25) / FXTAL) as u32;
    let [_, br2, br1, br0] = br.to_be_bytes();
    let [_, fd2, fd1, fd0] = fdev.to_be_bytes();
    let [f3, f2, f1, f0] = freq.to_be_bytes();
    let s = fastota::SYNC_WORD;
    let irq = (IRQ_TX_DONE | IRQ_RX_DONE | IRQ_CRC_ERR).to_be_bytes();
    r.write(&[0x80, 0x01]).await?; // SetStandby XOSC
    r.write(&[0x8A, 0x00]).await?; // SetPacketType GFSK
    // Bit rate, Gaussian BT 0.5, receiver bandwidth, frequency deviation.
    r.write(&[0x8B, br2, br1, br0, 0x09, p.rx_bw, fd2, fd1, fd0]).await?;
    r.write(&packet_params(p, 255)).await?;
    r.write(&[0x0D, 0x06, 0xC0, s[0], s[1], s[2], s[3], 0, 0, 0, 0]).await?; // sync word
    r.write(&[0x86, f3, f2, f1, f0]).await?;
    r.write(&[0x98, 0xD7, 0xDB]).await?; // image calibration 863-870 MHz
    r.write(&[0x95, 0x04, 0x07, 0x00, 0x01]).await?; // PA of the SX1262
    r.write(&[0x8E, dbm.clamp(-9, 22) as u8, p.ramp]).await?;
    r.write(&[0x8F, 0x00, 0x00]).await?; // buffer base addresses
    r.write(&[0x08, irq[0], irq[1], irq[0], irq[1], 0, 0, 0, 0]).await?; // IRQs on DIO1
    r.write(&[0x0D, 0x08, 0xAC, 0x96]).await?; // boosted receive gain
    // Back to the running crystal after each packet: starting it again would
    // cost about 11 ms per frame.
    r.write(&[0x93, 0x30]).await
}

struct Gfsk<'a, R: RawRadio> {
    radio: &'a mut R,
    profile: Profile,
    duty: &'a mut DutyCycle,
    listening: bool,
}

impl<R: RawRadio> Gfsk<'_, R> {
    async fn irq(&mut self) -> u16 {
        let mut b = [0u8; 2];
        let _ = self.radio.read(&[0x12], &mut b).await;
        let flags = u16::from_be_bytes(b);
        let [hi, lo] = flags.to_be_bytes();
        let _ = self.radio.write(&[0x02, hi, lo]).await; // ClearIrqStatus
        flags
    }

    async fn transmit(&mut self, frame: &[u8]) -> Result<(), RadioError> {
        if self.listening {
            self.listening = false;
            self.radio.write(&[0x80, 0x01]).await?;
        }
        self.radio.write(&packet_params(&self.profile, frame.len() as u8)).await?;
        self.radio.write_payload(&[0x0E, 0x00], frame).await?;
        self.radio.write(&[0x02, 0xFF, 0xFF]).await?;
        self.radio.rf_switch(2).await?;
        self.radio.write(&[0x83, 0, 0, 0]).await?; // SetTx
        let done = with_timeout(Duration::from_millis(100), self.radio.wait_irq()).await;
        let flags = self.irq().await;
        self.radio.rf_switch(0).await?;
        if done.is_ok() && flags & IRQ_TX_DONE != 0 { Ok(()) } else { Err(RadioError::TransmitTimeout) }
    }

    async fn arm(&mut self) -> Result<(), RadioError> {
        self.radio.write(&packet_params(&self.profile, 255)).await?;
        self.radio.write(&[0x02, 0xFF, 0xFF]).await?;
        self.radio.rf_switch(1).await?;
        self.radio.write(&[0x82, 0xFF, 0xFF, 0xFF]).await?; // SetRx, continuous
        self.listening = true;
        Ok(())
    }
}

impl<R: RawRadio> Link for Gfsk<'_, R> {
    fn now_ms(&self) -> u64 {
        Instant::now().as_millis()
    }

    async fn send(&mut self, frame: &[u8]) -> Result<(), LinkError> {
        health::RADIO.expect(health::now_s(), 0);
        // Every transmission counts towards the legal duty cycle.
        if !self.duty.try_consume(self.now_ms(), self.profile.airtime_us(frame.len())) {
            return Err(LinkError::Budget);
        }
        self.transmit(frame).await.map_err(|_| LinkError::Radio)
    }

    async fn recv(&mut self, buf: &mut [u8; MAX_FRAME], timeout_ms: u32) -> Option<usize> {
        health::RADIO.expect(health::now_s(), 0);
        if !self.listening && self.arm().await.is_err() {
            return None;
        }
        let until = Instant::now() + Duration::from_millis(timeout_ms as u64);
        loop {
            let left = until.checked_duration_since(Instant::now())?;
            with_timeout(left, self.radio.wait_irq()).await.ok()?.ok()?;
            let flags = self.irq().await;
            if flags & IRQ_RX_DONE == 0 || flags & IRQ_CRC_ERR != 0 {
                continue;
            }
            let mut at = [0u8; 2];
            self.radio.read(&[0x13], &mut at).await.ok()?; // GetRxBufferStatus
            let n = (at[0] as usize).min(MAX_FRAME);
            self.radio.read(&[0x1E, at[1]], &mut buf[..n]).await.ok()?;
            return Some(n);
        }
    }
}

struct NodeStore(Option<Buf>);

impl Store for NodeStore {
    fn buffer(&mut self) -> &mut [u8] {
        match &mut self.0 {
            Some(b) => b,
            None => &mut [],
        }
    }

    async fn store(&mut self, block: u16, len: usize) -> Stored {
        let Some(buf) = self.0.take() else { return Stored::Failed };
        FAST_UP.send(Up::Store { block, len, buf }).await;
        loop {
            health::RADIO.expect(health::now_s(), 20);
            match FAST_DOWN.receive().await {
                Down::Stored { result, buf } => {
                    self.0 = Some(buf);
                    return result;
                }
                Down::Block { buf, .. } => FAST_UP.send(Up::Free(buf)).await,
            }
        }
    }
}

struct NodeSource(Option<(u16, usize, Buf)>);

impl Source for NodeSource {
    async fn block(&mut self, block: u16) -> Option<&[u8]> {
        if self.0.as_ref().is_none_or(|h| h.0 != block) {
            if let Some((_, _, buf)) = self.0.take() {
                FAST_UP.send(Up::Free(buf)).await;
            }
            FAST_UP.send(Up::Need(block)).await;
            let until = Instant::now() + HOST_WAIT;
            loop {
                health::RADIO.expect(health::now_s(), HOST_WAIT.as_secs() as u32);
                match with_timeout(until.checked_duration_since(Instant::now())?, FAST_DOWN.receive()).await.ok()? {
                    Down::Block { block: b, len, buf } if b == block => {
                        self.0 = Some((b, len, buf));
                        break;
                    }
                    Down::Block { buf, .. } | Down::Stored { buf, .. } => FAST_UP.send(Up::Free(buf)).await,
                }
            }
        }
        self.0.as_ref().map(|(_, len, buf)| &buf[..*len])
    }

    fn progress(&mut self, block: u16, sent: u32, again: u32) {
        let _ = FAST_UP.try_send(Up::Progress { block, sent, again });
    }
}

/// Runs one session on a chip that is in standby, and reports its end to the
/// node. The caller must call `LoRa::init` afterwards.
pub(crate) async fn run<R: RawRadio>(radio: &mut R, duty: &mut DutyCycle, job: Job) -> (End, Option<Buf>) {
    let (profile, dbm) = match &job {
        Job::Receive { profile, dbm, .. } | Job::Send { profile, dbm, .. } => (*profile, *dbm),
    };
    let buffer = |job: Job| match job {
        Job::Receive { buf, .. } => Some(buf),
        Job::Send { .. } => None,
    };
    let Some(profile) = Profile::get(profile) else { return (End::Failed, buffer(job)) };
    // A session that cannot be finished within the duty cycle must not start.
    if let Job::Send { blocks, wire_bytes, .. } = &job
        && duty.available_us(Instant::now().as_millis()) < profile.estimate_us(*wire_bytes, *blocks)
    {
        return (End::Budget, None);
    }
    if setup(radio, &profile, dbm).await.is_err() {
        return (End::Radio, buffer(job));
    }
    let mut link = Gfsk { radio, profile, duty, listening: false };
    let done = match job {
        Job::Receive { session, blocks, first, buf, .. } => {
            let mut store = NodeStore(Some(buf));
            let end = fastota::receive(&mut link, &mut store, session, blocks, first).await;
            (end, store.0)
        }
        Job::Send { session, blocks, .. } => {
            let mut source = NodeSource(None);
            let end = fastota::send(&mut link, &mut source, session, blocks).await;
            (end, source.0.map(|h| h.2))
        }
    };
    let _ = link.radio.write(&[0x80, 0x00]).await;
    let _ = link.radio.rf_switch(0).await;
    done
}
