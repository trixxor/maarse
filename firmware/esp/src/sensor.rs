//! Sensor hardware on the ESP32-S3 boards, and deep sleep for sensor nodes.
//!
//! Heltec WiFi LoRa 32 V4: the pins that are free on the headers (the radio,
//! the PA, the OLED, the battery and the buttons use the rest):
//!
//! | pin id    | use                                                     |
//! |-----------|---------------------------------------------------------|
//! | 3, 6      | digital in/out                                          |
//! | 4         | digital in/out, or the analogue input (ADC1 channel 3)  |
//! | 38-41     | digital in/out (the GNSS header's pins; free without GNSS) |
//! | 47, 48    | I2C bus 1: SDA = 47, SCL = 48 (the OLED has its own bus) |
//!
//! Power a sensor from "Ve" (switched by Vext, off while asleep) or from 3V3.
//! The XIAO ESP32-S3 with the Wio-SX1262: D0 to D7 are free (GPIO1 to GPIO6, GPIO43
//! and GPIO44); I2C bus 0 is D4 = SDA (GPIO5) and D5 = SCL (GPIO6).
//!
//! **Deep sleep.** A node that sleeps switches the PA, the front end and Vext
//! off, the radio chip goes to sleep, and the chip deep sleeps until the next
//! cycle. The wake restarts the firmware; the node picks up what it needs from
//! flash (see node/sensor.rs), and the clock goes on in the RTC timer.

use core::sync::atomic::Ordering::Relaxed;
use embassy_futures::select::{Either, select};
use embassy_time::Timer;
use esp_hal::Async;
use esp_hal::gpio::{Flex, InputConfig, Level, OutputConfig, Pull as HPull};
use esp_hal::i2c::master::I2c;
use maarse_fw_common::bus::{ADC_REQ, ADC_USER_MV, OUT_DRIVE, RADIO_ASLEEP, SENSE_DONE, SENSE_REQ, SLEEP_REQ};
use maarse_fw_common::sensor_run::{self, Board};

/// The digital pins of a Heltec V4, by pin id (the GPIO number).
#[cfg(not(feature = "board-xiao-esp32s3"))]
pub const DIGITAL: [u8; 7] = [3, 4, 6, 38, 39, 40, 41];
/// The digital pins of a XIAO ESP32-S3 (D0 to D7): GPIO1 to GPIO6, then D6 = GPIO43 and D7 = GPIO44.
#[cfg(feature = "board-xiao-esp32s3")]
pub const DIGITAL: [u8; 8] = [1, 2, 3, 4, 5, 6, 43, 44];

pub struct Pins {
    pub gpio: [Option<Flex<'static>>; DIGITAL.len()],
    pub i2c: Option<I2c<'static, Async>>,
}

/// The pull in a pin step's mode (bits 0-1).
fn pull(mode: u8) -> HPull {
    match mode & 3 {
        1 => HPull::Up,
        2 => HPull::Down,
        _ => HPull::None,
    }
}

impl Board for Pins {
    type Bus = I2c<'static, Async>;

    async fn pin(&mut self, pin: u8, mode: u8) -> Option<bool> {
        let i = DIGITAL.iter().position(|d| *d == pin)?;
        let f = self.gpio[i].as_mut()?;
        f.set_output_enable(false);
        f.apply_input_config(&InputConfig::default().with_pull(pull(mode)));
        f.set_input_enable(true);
        Timer::after_micros(300).await;
        Some(f.is_high() ^ (mode & 4 != 0))
    }

    /// The state an output was last driven to.
    async fn output(&mut self, pin: u8, active_low: bool) -> Option<bool> {
        let i = DIGITAL.iter().position(|d| *d == pin)?;
        Some(self.gpio[i].as_mut()?.is_set_high() != active_low)
    }

    /// GPIO4, measured by the battery task, which owns the ADC.
    async fn analog(&mut self, pin: u8) -> Option<u16> {
        if pin != 4 {
            return None;
        }
        ADC_USER_MV.store(-1, Relaxed);
        ADC_REQ.signal(());
        for _ in 0..40 {
            Timer::after_millis(10).await;
            let mv = ADC_USER_MV.load(Relaxed);
            if mv >= 0 {
                return Some(mv.min(u16::MAX as i32) as u16);
            }
        }
        None
    }

    fn i2c(&mut self) -> Option<&mut I2c<'static, Async>> {
        self.i2c.as_mut()
    }
}

impl Pins {
    /// Drives an output: `on` is what a person asked for, `active_low` says that "on" is the low level.
    fn drive(&mut self, pin: u8, active_low: bool, on: bool) {
        let Some(i) = DIGITAL.iter().position(|d| *d == pin) else { return };
        if let Some(f) = self.gpio[i].as_mut() {
            // The level first, so that the pin does not blink when it becomes an output.
            f.set_level(if on != active_low { Level::High } else { Level::Low });
            f.set_input_enable(false);
            f.apply_output_config(&OutputConfig::default());
            f.set_output_enable(true);
        }
    }
}

#[embassy_executor::task]
pub async fn sensor_task(mut pins: Pins, outputs: heapless::Vec<(u8, bool), 2>) {
    // Every output starts off, whatever it was before a restart.
    for &(pin, active_low) in outputs.iter() {
        pins.drive(pin, active_low, false);
    }
    loop {
        // A command to an output goes first, so that the reading that follows it shows the new state.
        match select(OUT_DRIVE.wait(), SENSE_REQ.wait()).await {
            Either::First(list) => {
                for (pin, active_low, on) in list {
                    pins.drive(pin, active_low, on);
                }
            }
            Either::Second(program) => {
                let _ = SENSE_DONE.try_send(sensor_run::run(&program, &mut pins).await);
            }
        }
    }
}

/// Waits for the node's request to sleep, then switches everything off and
/// deep sleeps. The wake resets the chip.
#[embassy_executor::task]
pub async fn sleep_task(lpwr: esp_hal::peripherals::LPWR<'static>) {
    let secs = SLEEP_REQ.wait().await;
    // The radio loop puts the SX1262 to sleep; give it a moment.
    let _ = select(RADIO_ASLEEP.wait(), Timer::after_secs(3)).await;
    #[cfg(feature = "board-heltec-v4")]
    {
        use esp_hal::gpio::Output;
        // SAFETY: the pins were handed to code that leaked their drivers at
        // boot; nothing else uses them any more, and the chip sleeps next.
        unsafe {
            // PA power and chip enable of the front end off, battery divider off, Vext off.
            core::mem::forget(Output::new(esp_hal::peripherals::GPIO7::steal(), Level::Low, OutputConfig::default()));
            core::mem::forget(Output::new(esp_hal::peripherals::GPIO2::steal(), Level::Low, OutputConfig::default()));
            core::mem::forget(Output::new(esp_hal::peripherals::GPIO37::steal(), Level::Low, OutputConfig::default()));
            core::mem::forget(Output::new(esp_hal::peripherals::GPIO36::steal(), Level::High, OutputConfig::default()));
        }
    }
    // Wake pins (a reed switch, a button): the pin holds its level through the
    // sleep with its pull, and the opposite level wakes the chip. A pin that is
    // already at its wake level is not armed (it would wake the chip at once, every
    // time); the next timer wake looks again.
    let wake = maarse_fw_common::bus::WAKE_PINS.lock(|w| w.borrow().clone());
    for (pin, high) in wake {
        // SAFETY: the pin belongs to the sensor task, which is idle now; the chip sleeps next.
        let mut f = esp_hal::gpio::Flex::new(unsafe { esp_hal::gpio::AnyPin::steal(pin) });
        f.set_output_enable(false);
        f.apply_input_config(&InputConfig::default().with_pull(if high { HPull::Down } else { HPull::Up }));
        f.set_input_enable(true);
        Timer::after_micros(300).await;
        if f.is_high() != high {
            let _ = f.apply_wakeup_config(&esp_hal::gpio::WakeupConfig::default().with_low_power_path(true));
            f.listen(if high { esp_hal::gpio::Event::HighLevel } else { esp_hal::gpio::Event::LowLevel });
        }
        core::mem::forget(f);
    }
    let mut lp = esp_hal::rtc_cntl::sleep::LowPower::new(lpwr);
    lp.set_wakeup_deadline(esp_hal::time::Instant::now() + esp_hal::time::Duration::from_secs(secs as u64));
    lp.sleep_deep(esp_hal::rtc_cntl::sleep::RtcSleepConfig::deep())
}
