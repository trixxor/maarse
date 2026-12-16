//! Test signals for a sensor test build (feature `sensor-test`).
//!
//! The values of the built-in steps (battery, chip temperature, analogue
//! inputs and digital inputs) are made up as sweeps of the time since boot,
//! so that the true value at any moment is known and the whole chain (radio,
//! host, graphs, limits, Home Assistant) can be checked against it. A normal
//! build never contains this.
//!
//! | step | sweep | range | period |
//! |---|---|---|---|
//! | battery | triangle | 3300 to 4200 mV | 600 s |
//! | chip temperature | triangle | -10.0 to 40.0 °C | 900 s |
//! | analogue, pin id divisible by 3 | triangle | 0 to 2400 mV | 600 s |
//! | analogue, pin id leaves 1 | sawtooth | 0 to 2400 mV | 300 s |
//! | analogue, pin id leaves 2 | 8 steps | 0 to 2400 mV | 480 s |
//! | digital input | square | high for 30 s, low for 30 s | 60 s |
//!
//! The clock is the time since boot. A chip that deep sleeps restarts its
//! sweeps at every wake, so switch "Sleep between" off in the setup when you
//! test on an ESP32 board.

/// A triangle from `lo` to `hi` and back, once per `period` seconds, starting at `lo`.
pub fn triangle(t: u32, period: u32, lo: i32, hi: i32) -> i32 {
    let half = period / 2;
    let p = t % period;
    let up = if p < half { p } else { period - p };
    lo + ((hi - lo) as i64 * up as i64 / half as i64) as i32
}

/// A sawtooth from `lo` up to `hi`, once per `period` seconds.
pub fn sawtooth(t: u32, period: u32, lo: i32, hi: i32) -> i32 {
    lo + ((hi - lo) as i64 * (t % period) as i64 / period as i64) as i32
}

/// `steps` equal steps from `lo` to `hi` (the last step is `hi`), once per `period` seconds.
pub fn staircase(t: u32, period: u32, lo: i32, hi: i32, steps: u32) -> i32 {
    let k = (t % period) * steps / period;
    lo + ((hi - lo) as i64 * k as i64 / (steps - 1) as i64) as i32
}

pub fn battery_mv(t: u32) -> u16 {
    triangle(t, 600, 3300, 4200) as u16
}

/// In 0.1 °C.
pub fn chip_temp_dc(t: u32) -> i16 {
    triangle(t, 900, -100, 400) as i16
}

pub fn analog_mv(pin: u8, t: u32) -> u16 {
    (match pin % 3 {
        0 => triangle(t, 600, 0, 2400),
        1 => sawtooth(t, 300, 0, 2400),
        _ => staircase(t, 480, 0, 2400, 8),
    }) as u16
}

pub fn digital(t: u32) -> bool {
    t % 60 < 30
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_starts_low_peaks_in_the_middle_and_returns() {
        assert_eq!(triangle(0, 600, 0, 2400), 0);
        assert_eq!(triangle(150, 600, 0, 2400), 1200);
        assert_eq!(triangle(300, 600, 0, 2400), 2400);
        assert_eq!(triangle(450, 600, 0, 2400), 1200);
        assert_eq!(triangle(600, 600, 0, 2400), 0);
    }

    #[test]
    fn a_sawtooth_climbs_and_drops_at_the_period() {
        assert_eq!(sawtooth(0, 300, 0, 2400), 0);
        assert_eq!(sawtooth(150, 300, 0, 2400), 1200);
        assert_eq!(sawtooth(299, 300, 0, 2400), 2392);
        assert_eq!(sawtooth(300, 300, 0, 2400), 0);
    }

    #[test]
    fn a_staircase_holds_each_step_and_ends_on_the_top() {
        assert_eq!(staircase(0, 480, 0, 2400, 8), 0);
        assert_eq!(staircase(59, 480, 0, 2400, 8), 0);
        assert_eq!(staircase(60, 480, 0, 2400, 8), 2400 / 7);
        assert_eq!(staircase(479, 480, 0, 2400, 8), 2400);
    }

    #[test]
    fn the_built_in_values_stay_inside_their_ranges() {
        for t in (0..3600).step_by(7) {
            assert!((3300..=4200).contains(&battery_mv(t)));
            assert!((-100..=400).contains(&chip_temp_dc(t)));
            for pin in 0..9 {
                assert!(analog_mv(pin, t) <= 2400, "pin {pin} at {t}");
            }
        }
        assert!(digital(0) && digital(29) && !digital(30) && !digital(59) && digital(60));
    }
}
