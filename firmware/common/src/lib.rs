//! Shared firmware logic for Må:rse. Board crates (nRF52840, ESP32-S3)
//! provide radio, USB/serial, flash and possibly a display.

#![no_std]

#[cfg(feature = "sensor")]
pub mod bme280;
#[cfg(feature = "sensor")]
pub mod i2c_sensor;
pub mod bus;
pub mod fastradio;
pub mod gps;
pub mod health;
pub mod node;
pub mod power;
pub mod ota;
pub mod radio;
pub mod storage;
#[cfg(test)]
mod test_stubs;
