//! Lab only (feature `gfsk-lab`): raw GFSK on the SX1262 for the stage 0 measurement in
//! docs/maybe/gfsk-firmware-update-plan.md. Not part of any release build.
//!
//! The lab build replaces the node: USB is a plain text console, the radio belongs to this
//! module. lora-phy only does LoRa, so GFSK is driven with raw SX126x commands through the
//! vendored `raw` feature of lora-phy. `lora.init()` (a full reset) hands the chip back to
//! lora-phy afterwards; the `lora` console commands prove that it works again.
//!
//! Console (one command per line, answers start with `OK`, `ERR` or a result tag):
//!   cfg <kbps> <fdev_hz> <rxbw_hex> <dbm> <khz>   set the GFSK link (kept until reset)
//!   tx <n> <len> <gap_us>                          send n packets of len bytes
//!   rx <idle_ms> <first_ms>                        receive and count until idle / end marker
//!   lora tx | lora rx <ms>                         plain LoRa (869.525 MHz SF9/125) check
//!   ver                                            print the lab version

use crate::radio::Radio;
use core::fmt::Write as _;
use embassy_futures::join::join4;
use embassy_futures::select::{Either, select};
use embassy_nrf::Peri;
use embassy_nrf::peripherals::USBD;
use embassy_nrf::usb::Driver;
use embassy_nrf::usb::vbus_detect::SoftwareVbusDetect;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::{Builder, Config};
use heapless::String;
use lora_phy::RxMode;
use lora_phy::mod_params::{Bandwidth, CodingRate, SpreadingFactor};
use static_cell::StaticCell;

type Line = String<200>;
static CMD: Channel<CriticalSectionRawMutex, Line, 2> = Channel::new();
static OUT: Channel<CriticalSectionRawMutex, Line, 8> = Channel::new();

fn say(args: core::fmt::Arguments) {
    let mut l = Line::new();
    let _ = l.write_fmt(args);
    // Dropped when nobody reads the console.
    let _ = OUT.try_send(l);
}

async fn say_w(l: Line) {
    OUT.send(l).await;
}

fn fmt_line(args: core::fmt::Arguments) -> Line {
    let mut l = Line::new();
    let _ = l.write_fmt(args);
    l
}

macro_rules! say {
    ($($a:tt)*) => { say(format_args!($($a)*)) };
}

fn enter_uf2_bootloader() -> ! {
    const GPREGRET: *mut u32 = 0x4000_051C as *mut u32;
    unsafe { core::ptr::write_volatile(GPREGRET, 0x57) };
    cortex_m::peripheral::SCB::sys_reset();
}

#[embassy_executor::task]
pub async fn usb_task(usbd: Peri<'static, USBD>, irqs: crate::Irqs) {
    static VBUS: StaticCell<SoftwareVbusDetect> = StaticCell::new();
    let vbus = VBUS.init(SoftwareVbusDetect::new(true, true));
    let driver = Driver::new(usbd, irqs, &*vbus);
    let mut config = Config::new(0x1209, 0x7a6e);
    config.manufacturer = Some("Maarse");
    config.product = Some("Maarse-node");
    config.serial_number = Some("maarse");
    config.max_power = 100;
    config.max_packet_size_0 = 64;
    static CONFIG_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static BOS_DESC: StaticCell<[u8; 256]> = StaticCell::new();
    static MSOS_DESC: StaticCell<[u8; 64]> = StaticCell::new();
    static CONTROL_BUF: StaticCell<[u8; 64]> = StaticCell::new();
    static STATE: StaticCell<State> = StaticCell::new();
    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESC.init([0; 256]),
        BOS_DESC.init([0; 256]),
        MSOS_DESC.init([0; 64]),
        CONTROL_BUF.init([0; 64]),
    );
    let class = CdcAcmClass::new(&mut builder, STATE.init(State::new()), 64);
    let mut usb = builder.build();
    let (tx, mut rx, ctrl) = class.split_with_control();
    let tx = embassy_sync::mutex::Mutex::<embassy_sync::blocking_mutex::raw::NoopRawMutex, _>::new(tx);
    let reader = async {
        let mut buf = [0u8; 64];
        let mut line = Line::new();
        loop {
            rx.wait_connection().await;
            while let Ok(n) = rx.read_packet(&mut buf).await {
                for &b in &buf[..n] {
                    if b == b'\n' || b == b'\r' {
                        if !line.is_empty() {
                            let _ = CMD.try_send(core::mem::take(&mut line));
                        }
                    } else {
                        let _ = line.push(b as char);
                    }
                }
            }
        }
    };
    let writer = async {
        loop {
            let mut l = OUT.receive().await;
            let _ = l.push('\n');
            let mut tx = tx.lock().await;
            for chunk in l.as_bytes().chunks(64) {
                if tx.write_packet(chunk).await.is_err() {
                    break;
                }
            }
            if l.len() % 64 == 0 {
                let _ = tx.write_packet(&[]).await;
            }
        }
    };
    let touch = async {
        loop {
            ctrl.control_changed().await;
            if !ctrl.dtr() && tx.lock().await.line_coding().data_rate() == 1200 {
                Timer::after_millis(50).await;
                enter_uf2_bootloader();
            }
        }
    };
    join4(usb.run(), reader, writer, touch).await;
}

struct Cfg {
    kbps: u32,
    fdev_hz: u32,
    rxbw: u8,
    dbm: i8,
    freq_hz: u32,
    pre_bits: u32,
    /// 0 = continuous RX, 1 = single RX re-armed after every packet.
    rxm: u8,
    /// Extra IRQ bits on DIO1 (0x04 preamble detected, 0x08 sync word valid): counted only.
    irqx: u16,
    /// RSSI sampling while receiving (rxs, ms between samples; 0 = off) and the threshold in dBm.
    rxs: u32,
    hi: i32,
    /// Extra raw commands sent after the setup (tuning without a new flash).
    extra: heapless::Vec<heapless::Vec<u8, 12>, 6>,
}

const SYNC_BITS: u32 = 32;
const END_SEQ: u32 = 0xFFFF_FFFF;

type Sx = lora_phy::sx126x::Sx126x<
    embedded_hal_bus::spi::ExclusiveDevice<embassy_nrf::spim::Spim<'static>, embassy_nrf::gpio::Output<'static>, embassy_time::Delay>,
    lora_phy::iv::GenericSx126xInterfaceVariant<embassy_nrf::gpio::Output<'static>, embassy_nrf::gpio::Input<'static>>,
    lora_phy::sx126x::Sx1262,
>;

const FXTAL: u64 = 32_000_000;

async fn cmd(sx: &mut Sx, c: &[u8]) -> bool {
    sx.raw_write(c).await.is_ok()
}

/// Puts the chip into GFSK with the given link. The chip must have been through `lora.init()`
/// (regulator, DIO2 RF switch and TCXO are set there).
async fn gfsk_setup(sx: &mut Sx, c: &Cfg, payload_len: u8) -> bool {
    let br = (32 * FXTAL / (c.kbps as u64 * 1000)) as u32;
    let fdev = ((c.fdev_hz as u64) << 25) / FXTAL;
    let fdev = fdev as u32;
    let freq = (((c.freq_hz as u64) << 25) / FXTAL) as u32;
    let mut ok = true;
    ok &= cmd(sx, &[0x80, 0x01]).await; // SetStandby XOSC
    ok &= cmd(sx, &[0x8A, 0x00]).await; // SetPacketType GFSK
    ok &= cmd(sx, &[0x8B, (br >> 16) as u8, (br >> 8) as u8, br as u8, 0x09, c.rxbw, (fdev >> 16) as u8, (fdev >> 8) as u8, fdev as u8])
        .await; // BR, Gaussian BT 0.5, RX bandwidth, Fdev
    ok &= cmd(
        sx,
        &[
            0x8C,
            (c.pre_bits >> 8) as u8,
            c.pre_bits as u8,
            0x05, // preamble detector 16 bits
            SYNC_BITS as u8,
            0x00, // no address compare
            0x01, // variable length
            payload_len,
            0x02, // CRC 2 bytes
            0x01, // whitening on
        ],
    )
    .await;
    // Sync word 6A D3 1C E5 at 0x06C0.
    ok &= cmd(sx, &[0x0D, 0x06, 0xC0, 0x6A, 0xD3, 0x1C, 0xE5, 0, 0, 0, 0]).await;
    ok &= cmd(sx, &[0x86, (freq >> 24) as u8, (freq >> 16) as u8, (freq >> 8) as u8, freq as u8]).await;
    ok &= cmd(sx, &[0x98, 0xD7, 0xDB]).await; // image calibration 863-870 MHz
    ok &= cmd(sx, &[0x95, 0x04, 0x07, 0x00, 0x01]).await; // PA config for the SX1262
    // Power, PA ramp 40 us. With 200 us the XIAO transmitter lost 10 % (150 kbps) and up to all
    // packets (200 kbps) at a WisMesh Tag receiver (docs/maybe/gfsk-stage0-notes.md).
    ok &= cmd(sx, &[0x8E, c.dbm as u8, 0x02]).await;
    ok &= cmd(sx, &[0x8F, 0x00, 0x00]).await; // buffer base addresses
    // IRQ: TxDone | RxDone | CrcErr | Timeout on DIO1.
    let m = 0x0243 | c.irqx;
    ok &= cmd(sx, &[0x08, (m >> 8) as u8, m as u8, (m >> 8) as u8, m as u8, 0, 0, 0, 0]).await;
    ok &= cmd(sx, &[0x0D, 0x08, 0xAC, 0x96]).await; // RX boosted gain
    for e in c.extra.iter() {
        ok &= cmd(sx, e).await;
    }
    ok
}

async fn irq_flags(sx: &mut Sx) -> u16 {
    let mut b = [0u8; 2];
    let _ = sx.raw_read(&[0x12], &mut b).await;
    u16::from_be_bytes(b)
}

async fn clear_irq(sx: &mut Sx, m: u16) {
    let _ = sx.raw_write(&[0x02, (m >> 8) as u8, m as u8]).await;
}

fn fill(buf: &mut [u8], seq: u32) {
    buf[..4].copy_from_slice(&seq.to_le_bytes());
    for (i, b) in buf.iter_mut().enumerate().skip(4) {
        *b = (i as u32).wrapping_mul(7).wrapping_add(seq) as u8;
    }
}

fn check(buf: &[u8], seq: u32) -> bool {
    buf.iter().enumerate().skip(4).all(|(i, b)| *b == (i as u32).wrapping_mul(7).wrapping_add(seq) as u8)
}

async fn run_tx(radio: &mut Radio, c: &Cfg, n: u32, len: usize, gap_us: u64) {
    let len = len.clamp(8, 255);
    let sx = radio.radio_kind_mut();
    if !gfsk_setup(sx, c, len as u8).await {
        say!("ERR setup");
        return;
    }
    let _ = sx.raw_rf_switch(2).await;
    let mut buf = [0u8; 255];
    let (mut done, mut timeouts) = (0u32, 0u32);
    let t0 = Instant::now();
    for i in 0..n + 6 {
        let seq = if i < n { i } else { END_SEQ };
        fill(&mut buf[..len], seq);
        if sx.raw_write_payload(&[0x0E, 0x00], &buf[..len]).await.is_err() {
            say!("ERR spi");
            return;
        }
        let _ = sx.raw_write(&[0x83, 0, 0, 0]).await; // SetTx, no timeout
        match with_timeout(Duration::from_millis(1000), sx.raw_wait_irq()).await {
            Ok(_) => {
                let f = irq_flags(sx).await;
                clear_irq(sx, 0xFFFF).await;
                if f & 1 != 0 {
                    if i < n {
                        done += 1;
                    }
                } else {
                    timeouts += 1;
                }
            }
            Err(_) => {
                timeouts += 1;
                let _ = sx.raw_write(&[0x80, 0x01]).await;
            }
        }
        if gap_us > 0 {
            Timer::after_micros(gap_us).await;
        }
        // The end markers are not counted in the time.
        if i + 1 == n {
            let us = t0.elapsed().as_micros();
            let bits = c.pre_bits + SYNC_BITS + 8 + 8 * len as u32 + 16;
            let ideal_us = n as u64 * bits as u64 * 1_000_000 / (c.kbps as u64 * 1000);
            say!("TXDONE sent={} timeouts={} len={} kbps={} elapsed_us={} ideal_air_us={}", done, timeouts, len, c.kbps, us, ideal_us);
        }
    }
    let _ = sx.raw_rf_switch(0).await;
}

struct RxStats {
    ok: u32,
    crc: u32,
    bad: u32,
    max_seq: u32,
    rssi_sum: i64,
    rssi_min: i32,
    rssi_max: i32,
    proc_sum_us: u64,
    proc_max_us: u64,
    sizes: u32,
    bursts: u32,
    max_burst: u32,
    next_seq: u32,
    pre: u32,
    sync: u32,
}

async fn run_rx(radio: &mut Radio, c: &Cfg, idle_ms: u64, first_ms: u64) {
    let sx = radio.radio_kind_mut();
    if !gfsk_setup(sx, c, 255).await {
        say!("ERR setup");
        return;
    }
    let _ = sx.raw_rf_switch(1).await;
    clear_irq(sx, 0xFFFF).await;
    let rx_cmd: [u8; 4] = if c.rxm == 0 { [0x82, 0xFF, 0xFF, 0xFF] } else { [0x82, 0, 0, 0] };
    let _ = sx.raw_write(&rx_cmd).await; // SetRx continuous (or single)
    let mut misses: heapless::Vec<(u32, u32, u32), 40> = heapless::Vec::new();
    let mut prev_irq = Instant::now();
    let mut map = [0u8; 128];
    let mut peak = -200i32;
    let (mut lost_n, mut lost_hi, mut good_n, mut good_hi) = (0u32, 0u32, 0u32, 0u32);
    let mut crcmap = [0u8; 128];
    say!("OK rx armed");
    let mut st = RxStats { ok: 0, crc: 0, bad: 0, max_seq: 0, rssi_sum: 0, rssi_min: 0, rssi_max: -200, proc_sum_us: 0, proc_max_us: 0, sizes: 0, bursts: 0, max_burst: 0, next_seq: 0, pre: 0, sync: 0 };
    let start = Instant::now();
    let mut first: Option<Instant> = None;
    let mut last = start;
    let mut end_marker = false;
    let mut buf = [0u8; 255];
    loop {
        let wait = match first {
            None => Duration::from_micros(first_ms.saturating_mul(1000).saturating_sub(start.elapsed().as_micros())),
            Some(_) => Duration::from_micros(idle_ms.saturating_mul(1000).saturating_sub(last.elapsed().as_micros())),
        };
        if c.rxs == 0 {
            match with_timeout(wait, sx.raw_wait_irq()).await {
                Err(_) => break,
                Ok(_) => {}
            }
        } else {
            let end = Instant::now() + wait;
            let mut irq = false;
            while Instant::now() < end {
                match with_timeout(Duration::from_micros(c.rxs as u64), sx.raw_wait_irq()).await {
                    Ok(_) => {
                        irq = true;
                        break;
                    }
                    Err(_) => {
                        let mut b = [0u8; 1];
                        let _ = sx.raw_read(&[0x15], &mut b).await;
                        peak = peak.max(-(b[0] as i32) / 2);
                    }
                }
            }
            if !irq {
                break;
            }
        }
        let seen = Instant::now();
        let f = irq_flags(sx).await;
        clear_irq(sx, f & 0x024F).await;
        if f & 0x04 != 0 {
            st.pre += 1;
        }
        if f & 0x08 != 0 {
            st.sync += 1;
        }
        if f & 0x0242 == 0 {
            continue;
        }
        let dt_prev = seen.duration_since(prev_irq).as_micros() as u32;
        prev_irq = seen;
        if f & 0x40 != 0 {
            st.crc += 1;
            let k = (st.next_seq as usize).min(1023);
            crcmap[k / 8] |= 1 << (k % 8);
            first.get_or_insert(seen);
            last = seen;
            continue;
        }
        if f & 0x02 == 0 {
            continue;
        }
        let mut ps = [0u8; 3];
        let _ = sx.raw_read(&[0x14], &mut ps).await;
        let mut bs = [0u8; 2];
        let _ = sx.raw_read(&[0x13], &mut bs).await;
        let n = (bs[0] as usize).min(255);
        if n >= 8 {
            let _ = sx.raw_read(&[0x1E, bs[1]], &mut buf[..n]).await;
        }
        if c.rxm != 0 {
            let _ = sx.raw_write(&rx_cmd).await;
        }
        let proc_us = seen.elapsed().as_micros();
        first.get_or_insert(seen);
        last = seen;
        if n < 8 {
            st.bad += 1;
            continue;
        }
        let seq = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        if seq == END_SEQ {
            end_marker = true;
            break;
        }
        if !check(&buf[..n], seq) {
            st.bad += 1;
            continue;
        }
        if c.rxs != 0 {
            let hi = peak >= c.hi;
            if seq > st.next_seq {
                lost_n += 1;
                lost_hi += hi as u32;
            } else {
                good_n += 1;
                good_hi += hi as u32;
            }
            peak = -200;
        }
        if seq > st.next_seq {
            let _ = misses.push((st.next_seq, seq - st.next_seq, dt_prev));
            st.bursts += 1;
            st.max_burst = st.max_burst.max(seq - st.next_seq);
        }
        st.next_seq = seq + 1;
        if seq < 1024 {
            map[seq as usize / 8] |= 1 << (seq % 8);
        }
        st.ok += 1;
        st.sizes = n as u32;
        st.max_seq = st.max_seq.max(seq);
        let rssi = -(ps[1] as i32) / 2;
        st.rssi_sum += rssi as i64;
        st.rssi_min = if st.ok == 1 { rssi } else { st.rssi_min.min(rssi) };
        st.rssi_max = st.rssi_max.max(rssi);
        st.proc_sum_us += proc_us;
        st.proc_max_us = st.proc_max_us.max(proc_us);
    }
    // The chip's own counters (GetStats): packets received, CRC errors, length errors.
    let mut hw = [0u8; 6];
    let _ = sx.raw_read(&[0x10], &mut hw).await;
    let (hw_rx, hw_crc, hw_len) = (u16::from_be_bytes([hw[0], hw[1]]), u16::from_be_bytes([hw[2], hw[3]]), u16::from_be_bytes([hw[4], hw[5]]));
    let _ = sx.raw_write(&[0x80, 0x01]).await;
    let _ = sx.raw_rf_switch(0).await;
    let span_ms = first.map(|t| t.elapsed().as_millis()).unwrap_or(0);
    let avg_x10 = if st.ok > 0 { st.rssi_sum * 10 / st.ok as i64 } else { 0 };
    let proc_avg = if st.ok > 0 { st.proc_sum_us / st.ok as u64 } else { 0 };
    say_w(fmt_line(format_args!(
        "RXDONE ok={} crc={} bad={} maxseq={} len={} end_marker={} span_ms={} rssi_avg_x10={} rssi_min={} rssi_max={} proc_avg_us={} proc_max_us={} gaps={} max_gap={} hw_rx={} hw_crc={} hw_len={}",
        st.ok, st.crc, st.bad, st.max_seq, st.sizes, end_marker as u8, span_ms, avg_x10, st.rssi_min, st.rssi_max, proc_avg, st.proc_max_us, st.bursts, st.max_burst, hw_rx, hw_crc, hw_len
    )))
    .await;
    say_w(fmt_line(format_args!("EVT pre={} sync={} lost_gaps={} lost_hi={} good={} good_hi={}", st.pre, st.sync, lost_n, lost_hi, good_n, good_hi))).await;
    for ch in 0..8 {
        let mut l = Line::new();
        let _ = write!(l, "MAP {}", ch * 128);
        for b in &map[ch * 16..ch * 16 + 16] {
            let _ = write!(l, " {:02x}", b);
        }
        OUT.send(l).await;
    }
    for ch in 0..8 {
        let mut l = Line::new();
        let _ = write!(l, "CRCMAP {}", ch * 128);
        for b in &crcmap[ch * 16..ch * 16 + 16] {
            let _ = write!(l, " {:02x}", b);
        }
        OUT.send(l).await;
    }

}

/// Ambient scan: RX on, poll GetRssiInst for `ms` and report how often and how long the channel
/// is above `thr` dBm (other nodes' transmissions).
async fn rssi_scan(radio: &mut Radio, c: &Cfg, ms: u64, thr: i32) {
    let sx = radio.radio_kind_mut();
    if !gfsk_setup(sx, c, 255).await {
        say!("ERR setup");
        return;
    }
    let _ = sx.raw_rf_switch(1).await;
    clear_irq(sx, 0xFFFF).await;
    let _ = sx.raw_write(&[0x82, 0xFF, 0xFF, 0xFF]).await;
    Timer::after_millis(5).await;
    let t0 = Instant::now();
    let (mut n, mut above, mut maxr, mut events) = (0u32, 0u32, -200i32, 0u32);
    let (mut run_start, mut in_run) = (Instant::now(), false);
    let (mut longest, mut sum_run) = (0u64, 0u64);
    let mut hist = [0u32; 8]; // <-110, -110..-100, ..., >= -40
    while t0.elapsed().as_millis() < ms {
        let mut b = [0u8; 1];
        let _ = sx.raw_read(&[0x15], &mut b).await;
        let r = -(b[0] as i32) / 2;
        n += 1;
        maxr = maxr.max(r);
        let h = (((r + 120) / 10).clamp(0, 7)) as usize;
        hist[h] += 1;
        if r >= thr {
            above += 1;
            if !in_run {
                in_run = true;
                run_start = Instant::now();
                events += 1;
            }
        } else if in_run {
            in_run = false;
            let d = run_start.elapsed().as_micros();
            longest = longest.max(d);
            sum_run += d;
        }
    }
    let _ = sx.raw_write(&[0x80, 0x01]).await;
    let _ = sx.raw_rf_switch(0).await;
    say!("RSSISCAN n={} above={} events={} max={} longest_us={} sum_us={} hist={:?}", n, above, events, maxr, longest, sum_run, hist);
}

async fn lora_check(radio: &mut Radio, tx: bool, ms: u64) {
    if radio.init().await.is_err() {
        say!("ERR lora init");
        return;
    }
    let md = match radio.create_modulation_params(SpreadingFactor::_9, Bandwidth::_125KHz, CodingRate::_4_5, 869_525_000) {
        Ok(m) => m,
        Err(_) => {
            say!("ERR params");
            return;
        }
    };
    if tx {
        let mut pp = radio.create_tx_packet_params(8, false, true, false, &md).unwrap();
        let msg = b"MAARSE-LAB-LORA-AFTER-GFSK";
        if radio.prepare_for_tx(&md, &mut pp, 0, msg).await.is_err() {
            say!("ERR prep");
            return;
        }
        match radio.tx().await {
            Ok(_) => say!("LORATX ok"),
            Err(_) => say!("LORATX fail"),
        }
        let _ = radio.sleep(false).await;
    } else {
        let pp = radio.create_rx_packet_params(8, false, 64, true, false, &md).unwrap();
        if radio.prepare_for_rx(RxMode::Continuous, &md, &pp).await.is_err() {
            say!("ERR prep");
            return;
        }
        let mut buf = [0u8; 64];
        say!("OK lora rx armed");
        match with_timeout(Duration::from_millis(ms), radio.rx(&pp, &mut buf)).await {
            Ok(Ok((n, st))) => {
                let mut l = Line::new();
                let _ = write!(l, "LORARX rssi={} len={} text=", st.rssi, n);
                for &b in &buf[..n as usize] {
                    let _ = l.push(if (32..127).contains(&b) { b as char } else { '.' });
                }
                let _ = OUT.try_send(l);
            }
            Ok(Err(_)) => say!("LORARX error"),
            Err(_) => say!("LORARX timeout"),
        }
        let _ = radio.sleep(false).await;
    }
}

fn num(it: &mut core::str::SplitWhitespace, d: u64) -> u64 {
    it.next().and_then(|t| t.parse().ok()).unwrap_or(d)
}

#[embassy_executor::task]
pub async fn lab_task(mut radio: Radio, mut led: embassy_nrf::gpio::Output<'static>) {
    let mut c = Cfg { kbps: 100, fdev_hz: 25_000, rxbw: 0x1A, dbm: -9, freq_hz: 869_525_000, pre_bits: 32, rxm: 0, irqx: 0, rxs: 0, hi: -48, extra: heapless::Vec::new() };
    // No node loop runs in the lab build: stop the watchdog from waiting for its heartbeat.
    maarse_fw_common::health::NODE.rest();
    led.toggle();
    say!("OK gfsk-lab ready");
    loop {
        let line = match select(CMD.receive(), Timer::after_secs(5)).await {
            Either::First(l) => l,
            Either::Second(_) => {
                led.toggle();
                continue;
            }
        };
        let mut it = line.split_whitespace();
        match it.next().unwrap_or("") {
            "ver" => say!("OK gfsk-lab 1 spi={}", if cfg!(feature = "gfsk-lab-slowspi") { "1MHz" } else { "8MHz" }),
            "cfg" => {
                c.kbps = num(&mut it, 100) as u32;
                c.fdev_hz = num(&mut it, 25_000) as u32;
                c.rxbw = u8::from_str_radix(it.next().unwrap_or("1A"), 16).unwrap_or(0x1A);
                c.dbm = it.next().and_then(|t| t.parse().ok()).unwrap_or(-9);
                c.freq_hz = num(&mut it, 869_525) as u32 * 1000;
                c.pre_bits = num(&mut it, 32) as u32;
                say!("OK cfg kbps={} fdev={} rxbw={:02x} dbm={} freq={} pre={} extra={}", c.kbps, c.fdev_hz, c.rxbw, c.dbm, c.freq_hz, c.pre_bits, c.extra.len());
            }
            // xr clear | xr <hex bytes>: an extra raw SX126x command after every setup.
            "xr" => match it.next() {
                Some("clear") => {
                    c.extra.clear();
                    say!("OK xr cleared");
                }
                Some(h) => {
                    let mut v: heapless::Vec<u8, 12> = heapless::Vec::new();
                    let _ = v.push(u8::from_str_radix(h, 16).unwrap_or(0));
                    for t in it {
                        let _ = v.push(u8::from_str_radix(t, 16).unwrap_or(0));
                    }
                    let _ = c.extra.push(v);
                    say!("OK xr {}", c.extra.len());
                }
                None => say!("ERR xr"),
            },
            "hi" => {
                c.hi = it.next().and_then(|t| t.parse().ok()).unwrap_or(-48);
                c.rxs = num(&mut it, 500) as u32;
                say!("OK hi {} rxs {}", c.hi, c.rxs);
            }
            "irqx" => {
                c.irqx = (num(&mut it, 0) as u16) & 0x0C;
                say!("OK irqx {}", c.irqx);
            }
            "rxm" => {
                c.rxm = num(&mut it, 0) as u8;
                say!("OK rxm {}", c.rxm);
            }
            // reg <hexaddr> [count]: ReadRegister after a LoRa init + GFSK setup.
            "reg" => {
                let a = u16::from_str_radix(it.next().unwrap_or("0"), 16).unwrap_or(0);
                let n = (num(&mut it, 1) as usize).clamp(1, 16);
                let mut b = [0u8; 16];
                let _ = radio.radio_kind_mut().raw_read(&[0x1D, (a >> 8) as u8, a as u8, 0], &mut b[..n]).await;
                let mut l = Line::new();
                let _ = write!(l, "REG {:04x}:", a);
                for x in &b[..n] {
                    let _ = write!(l, " {:02x}", x);
                }
                let _ = OUT.try_send(l);
            }
            // setup: init as LoRa then GFSK setup (so that `reg` shows the GFSK state).
            "setup" => {
                if radio.init().await.is_err() {
                    say!("ERR init");
                } else if gfsk_setup(radio.radio_kind_mut(), &c, 255).await {
                    say!("OK setup");
                } else {
                    say!("ERR setup");
                }
            }
            "dev" => {
                let mut b = [0u8; 2];
                let _ = radio.radio_kind_mut().raw_read(&[0x17], &mut b).await;
                say!("DEVERR {:02x}{:02x}", b[0], b[1]);
            }
            "scan" => {
                let ms = num(&mut it, 5000);
                let thr = it.next().and_then(|t| t.parse().ok()).unwrap_or(-90);
                if radio.init().await.is_err() {
                    say!("ERR init");
                } else {
                    rssi_scan(&mut radio, &c, ms, thr).await;
                }
            }
            "tx" => {
                let n = num(&mut it, 100) as u32;
                let len = num(&mut it, 255) as usize;
                let gap = num(&mut it, 0);
                if radio.init().await.is_err() {
                    say!("ERR init");
                } else {
                    run_tx(&mut radio, &c, n, len, gap).await;
                }
            }
            "rx" => {
                let idle = num(&mut it, 1500);
                let first = num(&mut it, 30_000);
                if radio.init().await.is_err() {
                    say!("ERR init");
                } else {
                    run_rx(&mut radio, &c, idle, first).await;
                }
            }
            "lora" => match it.next() {
                Some("tx") => lora_check(&mut radio, true, 0).await,
                Some("rx") => {
                    let ms = num(&mut it, 10_000);
                    lora_check(&mut radio, false, ms).await
                }
                _ => say!("ERR lora tx|rx"),
            },
            _ => say!("ERR unknown"),
        }
    }
}
