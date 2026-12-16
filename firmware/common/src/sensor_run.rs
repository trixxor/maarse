//! Runs a sensor program (`maarse_core::sensor::program`) on a board. The
//! board only says how to read a pin and a voltage and lends its I2C bus.

#[cfg(not(feature = "sensor-test"))]
use crate::power;
#[cfg(not(feature = "sensor-test"))]
use core::sync::atomic::Ordering::Relaxed;
use embassy_time::Timer;
use embedded_hal_async::i2c::I2c;
use heapless::Vec;
use maarse_core::sensor::program::{MAX_CAL, MAX_RAW, MAX_READ, OUT_ACTIVE_LOW, Program, Step};

/// What one run of the program gave.
#[derive(Clone, Default)]
pub struct Reading {
    /// The bytes of the steps, in order (zeros for a step that failed).
    pub raw: Vec<u8, MAX_RAW>,
    /// The bytes of the steps that are read once (calibration).
    pub cal: Vec<u8, MAX_CAL>,
    /// Bit per step that gives bytes (not counting the calibration): it failed.
    pub failed: u16,
}

#[allow(async_fn_in_trait)]
pub trait Board {
    type Bus: I2c;
    /// Reads a pin: its pull and whether to invert are in `mode`.
    async fn pin(&mut self, pin: u8, mode: u8) -> Option<bool>;
    /// Millivolts on an analogue input.
    async fn analog(&mut self, pin: u8) -> Option<u16>;
    /// The state an output is in now (what the node has told the board to
    /// drive): `true` is on, whatever the polarity of the pin.
    async fn output(&mut self, pin: u8, active_low: bool) -> Option<bool>;
    fn i2c(&mut self) -> Option<&mut Self::Bus>;
}

/// Seconds since boot, the clock of the test sweeps.
#[cfg(feature = "sensor-test")]
fn test_clock() -> u32 {
    embassy_time::Instant::now().as_secs() as u32
}

pub async fn run<B: Board>(program: &[u8], board: &mut B) -> Reading {
    let mut r = Reading::default();
    let Ok(p) = Program::parse(program) else { return r };
    // A chip that did not take a command: what it answers afterwards is old.
    let mut deaf: u128 = 0;
    let mut outputs = 0;
    for (step, once) in p.steps() {
        let mut got = [0u8; MAX_READ];
        let ok = match step {
            Step::Battery => {
                #[cfg(feature = "sensor-test")]
                let mv = crate::sensor_test::battery_mv(test_clock());
                #[cfg(not(feature = "sensor-test"))]
                let mv = power::BATTERY_MV.load(Relaxed).min(u16::MAX as u32) as u16;
                got[..2].copy_from_slice(&mv.to_le_bytes());
                mv > 0
            }
            #[cfg(feature = "sensor-test")]
            Step::ChipTemp => {
                got[..2].copy_from_slice(&crate::sensor_test::chip_temp_dc(test_clock()).to_le_bytes());
                true
            }
            #[cfg(not(feature = "sensor-test"))]
            Step::ChipTemp => power::temperature_dc().map(|t| got[..2].copy_from_slice(&t.to_le_bytes())).is_some(),
            #[cfg(feature = "sensor-test")]
            Step::Pin { mode, .. } => {
                got[0] = (crate::sensor_test::digital(test_clock()) ^ (mode & 4 != 0)) as u8;
                true
            }
            #[cfg(not(feature = "sensor-test"))]
            Step::Pin { pin, mode } => board.pin(pin, mode).await.map(|v| got[0] = v as u8).is_some(),
            #[cfg(feature = "sensor-test")]
            Step::Analog { pin } => {
                got[..2].copy_from_slice(&crate::sensor_test::analog_mv(pin, test_clock()).to_le_bytes());
                true
            }
            #[cfg(not(feature = "sensor-test"))]
            Step::Analog { pin } => board.analog(pin).await.map(|mv| got[..2].copy_from_slice(&mv.to_le_bytes())).is_some(),
            Step::Output { pin, flags, .. } => board.output(pin, flags & OUT_ACTIVE_LOW != 0).await.map(|on| got[0] = on as u8).is_some(),
            Step::Write { addr, data } => {
                let ok = match board.i2c() {
                    Some(bus) => bus.write(addr, data).await.is_ok(),
                    None => false,
                };
                if !ok {
                    deaf |= 1 << (addr & 0x7f);
                }
                continue;
            }
            Step::Wait { ms } => {
                Timer::after_millis(ms as u64).await;
                continue;
            }
            Step::Read { addr, first, len } => {
                let buf = &mut got[..len as usize];
                deaf & 1 << (addr & 0x7f) == 0
                    && match board.i2c() {
                        Some(bus) if first.is_empty() => bus.read(addr, buf).await.is_ok(),
                        Some(bus) => bus.write_read(addr, first, buf).await.is_ok(),
                        None => false,
                    }
            }
        };
        if !ok {
            got = [0; MAX_READ];
        }
        let bytes = &got[..step.out_len()];
        if once {
            // Calibration with a hole in it is no calibration.
            if !ok || r.cal.extend_from_slice(bytes).is_err() {
                r.cal.clear();
                r.failed |= 1 << 15;
            }
        } else {
            let _ = r.raw.extend_from_slice(bytes);
            if !ok {
                r.failed |= 1 << outputs.min(14);
            }
            outputs += 1;
        }
    }
    r
}
