//! Sensor hardware on the nRF52840: reads the sources of the recipe and sets
//! the outputs.
//!
//! The XIAO nRF52840 with the Wio-SX1262 uses most of the header for the
//! radio (D1-D5 and D8-D10), so only these pins are free:
//!
//! | pin id | header | nRF pin | use                         |
//! |--------|--------|---------|-----------------------------|
//! | 0      | D0     | P0.02   | digital in/out              |
//! | 6      | D6     | P1.11   | digital in/out, or I2C SDA  |
//! | 7      | D7     | P1.12   | digital in/out, or I2C SCL  |
//!
//! A program with I2C steps takes D6 and D7 for the bus. Which of the two is
//! decided at start-up from the stored program (`Program::pin_plan`), and the
//! node restarts when a new program changes it.
//!
//! The RAK WisMesh Tag has no free pins: it only reads the battery and the
//! chip temperature.

use embassy_futures::select::{Either3, select3};
use embassy_nrf::gpio::{Flex, OutputDrive, Pull};
use embassy_nrf::twim::Twim;
use maarse_fw_common::bus::{OUT_DRIVE, PIN_WAKE, SENSE_DONE, SENSE_REQ};
use maarse_fw_common::sensor_run::{self, Board};

pub struct Pins {
    #[cfg(feature = "board-xiao-nrf52840")]
    pub d0: Flex<'static>,
    #[cfg(feature = "board-xiao-nrf52840")]
    pub d6: Option<Flex<'static>>,
    #[cfg(feature = "board-xiao-nrf52840")]
    pub d7: Option<Flex<'static>>,
    pub i2c: Option<Twim<'static>>,
}

/// The pull in a pin step's mode (bits 0-1).
fn pull(mode: u8) -> Pull {
    match mode & 3 {
        1 => Pull::Up,
        2 => Pull::Down,
        _ => Pull::None,
    }
}

impl Pins {
    fn pin(&mut self, id: u8) -> Option<&mut Flex<'static>> {
        match id {
            #[cfg(feature = "board-xiao-nrf52840")]
            0 => Some(&mut self.d0),
            #[cfg(feature = "board-xiao-nrf52840")]
            6 => self.d6.as_mut(),
            #[cfg(feature = "board-xiao-nrf52840")]
            7 => self.d7.as_mut(),
            _ => None,
        }
    }

    /// Drives an output: `on` is the state a person asked for, `active_low`
    /// says that "on" is the low level of the pin.
    fn drive(&mut self, pin: u8, active_low: bool, on: bool) {
        if let Some(f) = self.pin(pin) {
            // The level first, so that the pin does not blink when it becomes an output.
            if on != active_low {
                f.set_high();
            } else {
                f.set_low();
            }
            f.set_as_output(OutputDrive::Standard);
        }
    }
}

impl Board for Pins {
    type Bus = Twim<'static>;

    async fn pin(&mut self, pin: u8, mode: u8) -> Option<bool> {
        let f = Pins::pin(self, pin)?;
        f.set_as_input(pull(mode));
        // Let a pull-up settle before reading.
        embassy_time::Timer::after_micros(200).await;
        Some(f.is_high() ^ (mode & 4 != 0))
    }

    // No analogue input on this board yet.
    async fn analog(&mut self, _pin: u8) -> Option<u16> {
        None
    }

    async fn output(&mut self, pin: u8, active_low: bool) -> Option<bool> {
        Some(Pins::pin(self, pin)?.is_set_high() != active_low)
    }

    fn i2c(&mut self) -> Option<&mut Twim<'static>> {
        self.i2c.as_mut()
    }
}

/// Waits for the first wake pin to go to its wake level (a reed switch, a
/// button) and says which. The pin is level-triggered by the chip's PORT
/// event, so the CPU can sleep meanwhile (System ON). A pin that is still at
/// its wake level is waited for after it has been away: one event, one wake.
#[cfg(feature = "board-xiao-nrf52840")]
async fn wait_wake(pins: &mut Pins, wake: &[(u8, bool)]) -> u8 {
    async fn one(f: Option<&mut Flex<'static>>, high: Option<bool>, id: u8) -> u8 {
        match (f, high) {
            (Some(f), Some(true)) => {
                f.wait_for_rising_edge().await;
                id
            }
            (Some(f), Some(false)) => {
                f.wait_for_falling_edge().await;
                id
            }
            _ => core::future::pending().await,
        }
    }
    let level = |id: u8| wake.iter().find(|w| w.0 == id).map(|w| w.1);
    let Pins { d0, d6, d7, .. } = pins;
    match select3(one(Some(d0), level(0), 0), one(d6.as_mut(), level(6), 6), one(d7.as_mut(), level(7), 7)).await {
        Either3::First(p) | Either3::Second(p) | Either3::Third(p) => p,
    }
}

#[cfg(not(feature = "board-xiao-nrf52840"))]
async fn wait_wake(_pins: &mut Pins, _wake: &[(u8, bool)]) -> u8 {
    core::future::pending().await
}

#[embassy_executor::task]
pub async fn sensor_task(mut pins: Pins, wake: heapless::Vec<(u8, bool), 2>, outputs: heapless::Vec<(u8, bool), 2>) {
    // Every output starts off, whatever it was before a restart.
    for &(pin, active_low) in outputs.iter() {
        pins.drive(pin, active_low, false);
    }
    loop {
        // Wake pins are inputs held at the level that does not wake the node.
        for &(pin, high) in wake.iter() {
            if let Some(f) = pins.pin(pin) {
                f.set_as_input(if high { Pull::Down } else { Pull::Up });
            }
        }
        let woke = wait_wake(&mut pins, &wake);
        // A command to an output goes first, so that the reading that follows it shows the new state.
        match select3(OUT_DRIVE.wait(), SENSE_REQ.wait(), woke).await {
            Either3::First(list) => {
                for (pin, active_low, on) in list {
                    pins.drive(pin, active_low, on);
                }
            }
            Either3::Second(program) => {
                let _ = SENSE_DONE.try_send(sensor_run::run(&program, &mut pins).await);
            }
            Either3::Third(pin) => PIN_WAKE.signal(pin),
        }
    }
}
