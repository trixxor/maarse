//! Power report: an estimate of the charge used since boot, from the board's
//! current profile (base + receive + transmit current) and the measured TX
//! on-time. The boards cannot measure current.

use super::{FwNode, Settings, emit, now_ms};
use crate::bus::RSTATS;
use crate::power;
use core::sync::atomic::Ordering::Relaxed;
use maarse_core::battery;
use maarse_core::companion::{Command, Event, PowerReport};
use rand_core::{CryptoRng, RngCore};

pub(super) struct Usage {
    /// Uptime and the radio's airtime counter at the last count.
    acc_at_ms: u64,
    acc_tx_ms: u32,
    ms: u64,
    tx_ms: u64,
    /// Estimated charge in mA*ms.
    charge: u64,
}

impl Usage {
    pub(super) fn new() -> Self {
        Usage { acc_at_ms: now_ms(), acc_tx_ms: 0, ms: 0, tx_ms: 0, charge: 0 }
    }
}

impl<R: RngCore + CryptoRng, S: Settings> FwNode<R, S> {
    /// `GetPower`. Returns the command if it does not belong here.
    pub(super) fn power_command(&mut self, cmd: Command) -> Option<Command> {
        match cmd {
            Command::GetPower => {
                self.power_account();
                emit(&Event::Power(self.power_report()));
            }
            other => return Some(other),
        }
        None
    }

    /// Adds the time since the last call to the account. Called before the
    /// radio settings change, so each stretch uses its own transmit current.
    pub(super) fn power_account(&mut self) {
        let now = now_ms();
        let tx_total = RSTATS.airtime_ms.load(Relaxed);
        let u = &mut self.usage;
        let dt = now.saturating_sub(u.acc_at_ms);
        let tx = tx_total.wrapping_sub(u.acc_tx_ms) as u64;
        u.acc_at_ms = now;
        u.acc_tx_ms = tx_total;
        u.ms += dt;
        u.tx_ms += tx.min(dt);
        u.charge += battery::charge_ma_ms(
            power::BASE_MA_X10.load(Relaxed),
            power::RX_MA_X10.load(Relaxed),
            power::tx_ma_x10(self.radio.tx_power_dbm),
            dt,
            tx,
        );
    }

    fn power_report(&self) -> PowerReport {
        let u = &self.usage;
        let c = |v: u32| v.min(u16::MAX as u32) as u16;
        let w = |v: u64| v.min(u32::MAX as u64) as u32;
        PowerReport {
            uptime_s: self.started.elapsed().as_secs() as u32,
            battery_mv: c(power::BATTERY_MV.load(Relaxed)),
            ext_power: power::EXT_POWER.load(Relaxed).clamp(-1, 1) as i8,
            tx_power_dbm: self.radio.tx_power_dbm,
            base_ma_x10: c(power::BASE_MA_X10.load(Relaxed)),
            rx_ma_x10: c(power::RX_MA_X10.load(Relaxed)),
            tx_ma_x10: c(power::tx_ma_x10(self.radio.tx_power_dbm)),
            tx_packets: RSTATS.tx_ok.load(Relaxed),
            secs: w(u.ms / 1000),
            tx_ms: w(u.tx_ms),
            charge_mas: w(u.charge / 1000),
        }
    }
}
