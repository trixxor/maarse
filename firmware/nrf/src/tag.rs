//! RAK WisMesh Tag: button, LEDs, buzzer, power off and GPS.
//!
//! Pins (RAK4630 module, same as MeshCore's `rak_wismesh_tag` variant):
//!
//! | what         | pin   | use                                                   |
//! |--------------|-------|-------------------------------------------------------|
//! | green LED    | P1.03 | lit while the radio transmits (`radio.rs`)            |
//! | blue LED     | P1.04 | status (this file); lit from the start until `ui_task` runs |
//! | button       | P0.09 | active low, pull-up (the NFC1 pin, used as GPIO)      |
//! | buzzer       | P0.21 | a passive piezo, driven by the PWM block (PWM0)       |
//! | GPS enable   | P1.02 | high = module on                                      |
//! | GPS UART     | P0.15 (RX), P0.16 (TX) | 9600 baud NMEA                        |
//! | I2C          | P0.25 (SDA), P0.24 (SCL) | not used: no sensor setups on the tag |
//!
//! Button: one click shows the battery level (1-4 blinks), a double click mutes or unmutes
//! the buzzer, holding it for 3 seconds powers the tag off (a press wakes it again).
//!
//! Blue LED: lit from power-up until the node is running, so a tag that hangs while
//! starting shows a steady light. Then one short blink every 4 seconds when running, two
//! when a phone is connected over Bluetooth, five fast ones when the radio does not answer,
//! one long one when the battery is low. Three quick blinks and two notes for a message.
//!
//! Tones (`maarse_core::tones`): the node picks one for a message when this radio is the
//! node; a host or phone that uses the radio as its modem asks for one. Alarms break into
//! a tone that is playing, a button press stops it, and muting silences everything.

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use embassy_futures::select::{Either, Either3, select, select3};
use embassy_nrf::Peri;
use embassy_nrf::gpio::{Input, Output};
use embassy_nrf::peripherals::{P0_21, PWM0};
use embassy_nrf::pwm::{Config, Prescaler, SequenceConfig, SequencePwm, SingleSequenceMode, SingleSequencer};
use embassy_nrf::uarte::UarteRxWithIdle;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use maarse_core::nmea::{Parser, Sentence};
use maarse_core::tones;
use maarse_fw_common::{bus, gps, power};

/// The buzzer is muted (RAM only: it is on again after a restart).
pub static MUTED: AtomicBool = AtomicBool::new(false);
/// The SX1262 did not answer at start-up.
pub static RADIO_FAILED: AtomicBool = AtomicBool::new(false);

/// Below this the battery blinks as low (mV), unless external power is connected.
const LOW_BATTERY_MV: u32 = 3400;
/// Seconds between the status blinks.
const BEAT_S: u64 = 4;
/// Holding the button this long powers the tag off.
const LONG_PRESS_MS: u64 = 3000;
/// A second click within this time is a double click.
const DOUBLE_MS: u64 = 350;

struct Ui {
    blue: Output<'static>,
    pwm: Peri<'static, PWM0>,
    buzzer: Peri<'static, P0_21>,
}

impl Ui {
    async fn blink(&mut self, on_ms: u64, off_ms: u64, times: u32) {
        for _ in 0..times {
            self.blue.set_high();
            Timer::after_millis(on_ms).await;
            self.blue.set_low();
            Timer::after_millis(off_ms).await;
        }
    }

    /// Plays a note; `hz` 0 is a pause. The PWM block makes the square wave on its own
    /// (no waiting for it in code); dropping this future stops the sound.
    async fn note(&mut self, hz: u32, ms: u64) {
        if hz == 0 {
            Timer::after_millis(ms).await;
            return;
        }
        let mut config = Config::default();
        // 16 MHz / 16: the counter runs at 1 MHz, so the top value is the period in us.
        config.prescaler = Prescaler::Div16;
        config.max_duty = (1_000_000 / hz).clamp(3, 32767) as u16;
        let words = [config.max_duty / 2];
        let Ok(mut pwm) = SequencePwm::new_1ch(self.pwm.reborrow(), self.buzzer.reborrow(), config) else { return };
        let wave = SingleSequencer::new(&mut pwm, &words, SequenceConfig::default());
        let _ = wave.start(SingleSequenceMode::Infinite);
        Timer::after_millis(ms).await;
    }

    async fn melody(&mut self, notes: &[(u32, u64)]) {
        for &(hz, ms) in notes {
            self.note(hz, ms).await;
        }
    }

    /// Plays a tune to its end. An urgent one takes its place, others are dropped.
    /// True when the button was pressed: that stops the tune.
    async fn play(&mut self, mut tune: bus::Tune, button: &mut Input<'static>) -> bool {
        let pressed = loop {
            if tune.notes.is_empty() {
                break false;
            }
            if MUTED.load(Relaxed) {
                self.blink(60, 80, 3).await;
                break false;
            }
            self.blue.set_high();
            let sound = async {
                for (pitch, ms) in tones::notes(&tune.notes) {
                    let hz = if pitch == 0 { 0 } else { tones::frequency(pitch) };
                    self.note(hz, u64::from(ms)).await;
                }
            };
            let next = async {
                loop {
                    let next = bus::TUNE.wait().await;
                    if next.urgent || next.notes.is_empty() {
                        break next;
                    }
                }
            };
            match select3(sound, button.wait_for_low(), next).await {
                Either3::First(()) => break false,
                Either3::Second(()) => break true,
                Either3::Third(next) => tune = next,
            }
        };
        self.blue.set_low();
        pressed
    }

    /// A message came in: three blinks (its tone comes through `bus::TUNE`).
    async fn on_message(&mut self) {
        self.blink(60, 80, 3).await;
    }

    async fn heartbeat(&mut self) {
        let batt = power::BATTERY_MV.load(Relaxed);
        let ext = power::EXT_POWER.load(Relaxed) == 1;
        if RADIO_FAILED.load(Relaxed) {
            self.blink(50, 90, 5).await;
        } else if batt != 0 && batt < LOW_BATTERY_MV && !ext {
            self.blink(400, 0, 1).await;
        } else if bus::BLE_CONNECTED.load(Relaxed) {
            self.blink(40, 120, 2).await;
        } else {
            self.blink(30, 0, 1).await;
        }
    }

    /// One click: 1-4 blinks for the battery level.
    async fn show_battery(&mut self) {
        let mv = power::BATTERY_MV.load(Relaxed);
        let n = match mv {
            0 => 1,
            1..3500 => 1,
            3500..3700 => 2,
            3700..3900 => 3,
            _ => 4,
        };
        self.blink(250, 250, n).await;
    }

    async fn toggle_mute(&mut self) {
        let muted = !MUTED.load(Relaxed);
        MUTED.store(muted, Relaxed);
        if muted {
            self.blink(80, 80, 2).await;
        } else {
            self.blue.set_high();
            self.melody(&[(1500, 70), (2000, 90)]).await;
            self.blue.set_low();
        }
    }
}

/// Button, LED patterns and buzzer.
#[embassy_executor::task]
pub async fn ui_task(blue: Output<'static>, pwm: Peri<'static, PWM0>, buzzer: Peri<'static, P0_21>, mut button: Input<'static>) {
    let mut ui = Ui { blue, pwm, buzzer };
    // Woken by a press: wait for the button to be released, or it would count as a long press.
    let _ = with_timeout(Duration::from_secs(5), button.wait_for_high()).await;
    ui.blue.set_low();
    if !MUTED.load(Relaxed) {
        ui.note(2200, 40).await;
    }
    let mut seen = bus::MSG_COUNT.load(Relaxed);
    let mut next_beat = Instant::now() + Duration::from_secs(BEAT_S);
    loop {
        match select(button.wait_for_low(), select(Timer::after_millis(250), bus::TUNE.wait())).await {
            Either::First(()) => handle_button(&mut ui, &mut button).await,
            Either::Second(Either::Second(tune)) => {
                if ui.play(tune, &mut button).await {
                    handle_button(&mut ui, &mut button).await;
                }
            }
            Either::Second(Either::First(())) => {
                let n = bus::MSG_COUNT.load(Relaxed);
                if n != seen {
                    seen = n;
                    ui.on_message().await;
                } else if Instant::now() >= next_beat {
                    ui.heartbeat().await;
                    next_beat = Instant::now() + Duration::from_secs(BEAT_S);
                }
            }
        }
    }
}

async fn handle_button(ui: &mut Ui, button: &mut Input<'static>) {
    Timer::after_millis(30).await; // contact bounce
    if button.is_high() {
        return;
    }
    if with_timeout(Duration::from_millis(LONG_PRESS_MS), button.wait_for_high()).await.is_err() {
        power_off(ui, button).await;
    }
    // Released: a second click soon after makes it a double click.
    if with_timeout(Duration::from_millis(DOUBLE_MS), button.wait_for_low()).await.is_ok() {
        let _ = with_timeout(Duration::from_secs(2), button.wait_for_high()).await;
        ui.toggle_mute().await;
    } else {
        ui.show_battery().await;
    }
}

/// Switches the tag off (System OFF, about 2 µA); the button wakes it.
async fn power_off(ui: &mut Ui, button: &mut Input<'static>) -> ! {
    ui.blue.set_high();
    ui.melody(&[(2000, 90), (1500, 90), (1000, 160)]).await;
    // The radio first: it must not be left transmitting or listening.
    bus::RADIO_SLEEP.signal(true);
    let _ = with_timeout(Duration::from_secs(1), bus::RADIO_ASLEEP.wait()).await;
    ui.blue.set_low();
    // Wait for the release, or the sense below would wake the chip at once.
    button.wait_for_high().await;
    Timer::after_millis(100).await;
    // Switched off on purpose is not a failed start.
    crate::watchdog::app_up();
    cortex_m::interrupt::disable();
    // SAFETY: plain register writes to the GPIO and POWER blocks, which always exist. The
    // GPS module and the LEDs go off (P1.02, P1.03, P1.04); the button pin (P0.09) gets a
    // pull-up and wakes the chip on a low level; then System OFF, which does not return.
    unsafe {
        const P1_OUTCLR: *mut u32 = 0x5000_080C as *mut u32;
        const P0_PIN_CNF9: *mut u32 = (0x5000_0700 + 4 * 9) as *mut u32;
        const POWER_SYSTEMOFF: *mut u32 = 0x4000_0500 as *mut u32;
        core::ptr::write_volatile(P1_OUTCLR, (1 << 2) | (1 << 3) | (1 << 4));
        // Input, connected, pull-up, sense low.
        core::ptr::write_volatile(P0_PIN_CNF9, (3 << 16) | (3 << 2));
        core::ptr::write_volatile(POWER_SYSTEMOFF, 1);
    }
    loop {
        cortex_m::asm::wfe();
    }
}

/// Powers the GPS module while the node shares a position, and keeps the latest fix.
#[embassy_executor::task]
pub async fn gps_task(mut enable: Output<'static>, mut rx: UarteRxWithIdle<'static>) {
    gps::HAS_MODULE.store(true, Relaxed);
    let mut parser = Parser::new();
    let mut buf = [0u8; 64];
    loop {
        if !gps::WANTED.load(Relaxed) {
            enable.set_low();
            Timer::after_secs(2).await;
            continue;
        }
        enable.set_high();
        gps::BYTES.store(0, Relaxed);
        gps::SATS.store(gps::NO_DATA, Relaxed);
        gps::SATS_VIEW.store(gps::NO_DATA, Relaxed);
        gps::clear();
        while gps::WANTED.load(Relaxed) {
            if let Ok(Ok(n)) = with_timeout(Duration::from_secs(2), rx.read_until_idle(&mut buf)).await {
                gps::BYTES.fetch_add(n as u32, Relaxed);
                for &b in &buf[..n] {
                    let mut next = parser.feed(b);
                    while let Some(sentence) = next {
                        let now = Instant::now().as_secs() as u32;
                        match sentence {
                            Sentence::Fix { lat_e7, lon_e7 } => gps::store_fix(lat_e7, lon_e7, now),
                            Sentence::Sats(n) => gps::SATS.store(n as u32, Relaxed),
                            Sentence::InView(n) => gps::SATS_VIEW.store(n as u32, Relaxed),
                            Sentence::Alt(dm) => gps::ALT_DM.store(dm, Relaxed),
                            Sentence::Hdop(h) => gps::HDOP_X10.store(h as u32, Relaxed),
                            Sentence::Motion { speed_cms, course } => {
                                gps::SPEED_CMS.store(speed_cms as u32, Relaxed);
                                gps::COURSE.store(course as u32, Relaxed);
                            }
                            Sentence::Utc(t) => gps::UTC.store(t, Relaxed),
                            Sentence::Sat { sys, prn, elevation, azimuth, snr } => gps::note_sat(sys, prn, elevation, azimuth, snr, now),
                            Sentence::Used { prns, n } => gps::note_used(&prns[..n as usize], now),
                            Sentence::NoFix => {}
                        }
                        next = parser.next();
                    }
                }
            }
        }
        enable.set_low();
    }
}
