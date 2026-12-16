//! Shared firmware logic for Må:rse. Board crates (nRF52840, ESP32-S3)
//! provide radio, USB/serial, flash and possibly a display.

#![no_std]

pub mod bus;
pub mod fastradio;
pub mod gps;
pub mod health;
pub mod node;
pub mod power;
pub mod ota;
pub mod radio;
#[cfg(feature = "sensor")]
pub mod sensor_run;
#[cfg(feature = "sensor-test")]
pub mod sensor_test;
pub mod storage;
#[cfg(test)]
mod test_stubs;
