//! Automatic forest mode: the role "auto".
//!
//! A node set to auto is a client while a repeater or anchor is in range and
//! becomes a relay when none has been heard for [`AUTO_SWITCH_MS`]. It also
//! becomes an edge bridge for a neighbour without coverage. The same code runs
//! in a radio's firmware and in a host (phone, computer, server), so a role
//! means the same everywhere. The caller owns the clock, the random numbers and
//! the way a role is applied (carry settings, announce soon).
//!
//! Measured in maarse-sim (docs/denmark/README.md, "Automatic forest mode" and
//! "Edge bridges").

use crate::router::{Role, Router};

/// Stored role value for auto, beyond the router's roles 0-3.
pub const ROLE_AUTO: u8 = 4;
/// Relay after this long without a repeater or anchor in range, client again
/// after hearing one this long without a break. In maarse-sim 2 min beat 10 min
/// in the forest and in a town.
pub const AUTO_SWITCH_MS: u64 = 120_000;
/// How often [`AutoRole::step`] should run.
pub const AUTO_CHECK_MS: u64 = 15_000;
/// Copies per message a relay carries.
pub const RELAY_CARRY_COPIES: u8 = 4;

/// Why the role changed (for the log).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// A neighbour without coverage has no bridge: relay for it.
    EdgeBridge,
    /// No repeater in range: forest mode on.
    ForestOn,
    /// A repeater is in range and nobody needs us as a bridge: forest mode off.
    ForestOff,
}

impl Change {
    pub fn text(self) -> &'static str {
        match self {
            Change::EdgeBridge => "A neighbor without coverage has no bridge: relaying for it (edge bridge)",
            Change::ForestOn => "No repeater in range: forest mode on (this node relays)",
            Change::ForestOff => "A repeater is in range and no neighbor needs us as a bridge: forest mode off",
        }
    }
}

/// The state of automatic forest mode.
#[derive(Clone, Copy, Debug)]
pub struct AutoRole {
    rep_last_ms: u64,
    rep_since_ms: Option<u64>,
    next_check_ms: u64,
}

impl AutoRole {
    /// Starts as a client: forest mode only if no repeater shows up.
    pub fn new(now_ms: u64) -> Self {
        AutoRole { rep_last_ms: now_ms, rep_since_ms: None, next_check_ms: now_ms + AUTO_CHECK_MS }
    }

    /// Time of the next check, in the caller's milliseconds.
    pub fn next_check_ms(&self) -> u64 {
        self.next_check_ms
    }

    pub fn due(&self, now_ms: u64) -> bool {
        now_ms >= self.next_check_ms
    }

    /// One check. Returns the role to switch to, if any; the caller applies it
    /// (`Router::set_role`, carry copies) and then announces soon, because
    /// neighbours learn a role only from announces and hellos.
    ///
    /// Edge bridges, after OLSR multipoint relays: nodes without coverage choose
    /// a bridge (the nearest one heard announcing, lowest ID) and name it in
    /// their announces. We stay a bridge while a neighbour names us, and step in
    /// for a neighbour without coverage that has no bridge yet, once we have had
    /// steady coverage for 2 min (after a mass restart every neighbour first
    /// looks uncovered). A client steps in with chance 1 / (1 + neighbours that
    /// hear a repeater too), at least 1/4 per check, so the person on a hill
    /// takes the job at once while nodes along a town's coverage edge leave room
    /// for the first one. A moving node (car) never bridges: it would leave the
    /// group soon.
    pub fn step<const R: usize, const D: usize>(&mut self, router: &Router<R, D>, now_ms: u64, mut rng: impl FnMut() -> u32) -> Option<(Role, Change)> {
        self.next_check_ms = now_ms + AUTO_CHECK_MS;
        let hears = router.hears_repeater(now_ms);
        if hears {
            self.rep_last_ms = now_ms;
            if self.rep_since_ms.is_none() {
                self.rep_since_ms = Some(now_ms);
            }
        } else {
            self.rep_since_ms = None;
        }
        let long = |since: Option<u64>| since.is_some_and(|s| now_ms.saturating_sub(s) >= AUTO_SWITCH_MS);
        let steady = !router.mobile && (router.role == Role::Relay || long(self.rep_since_ms));
        let mut edge = false;
        if hears && steady {
            edge = router.unserved_neighbor(now_ms) || (router.role == Role::Relay && router.bridge_named(now_ms));
            if edge && router.role == Role::Client {
                let rivals = router.covered_neighbors(now_ms) as u32;
                // Chance max(1 / (1 + rivals), 1/4).
                edge = rivals <= 3 || rng() % 4 == 0;
                if edge && rivals > 0 && rivals <= 3 {
                    edge = rng() % (1 + rivals) == 0;
                }
            }
        }
        if edge {
            self.rep_since_ms = Some(now_ms);
        }
        match router.role {
            Role::Client if edge => Some((Role::Relay, Change::EdgeBridge)),
            Role::Client if !hears && now_ms.saturating_sub(self.rep_last_ms) >= AUTO_SWITCH_MS => Some((Role::Relay, Change::ForestOn)),
            Role::Relay if hears && !edge && long(self.rep_since_ms) => Some((Role::Client, Change::ForestOff)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addr::Address;

    fn router(role: Role) -> Router<32, 64> {
        Router::new(Address([7; 16]), role)
    }

    #[test]
    fn a_client_with_no_repeater_becomes_a_relay_after_two_minutes() {
        let r = router(Role::Client);
        let mut auto = AutoRole::new(0);
        assert_eq!(auto.step(&r, 60_000, || 0), None, "not yet");
        assert_eq!(auto.step(&r, 119_000, || 0), None, "not yet");
        assert_eq!(auto.step(&r, 120_000, || 0), Some((Role::Relay, Change::ForestOn)));
    }

    #[test]
    fn the_check_runs_every_fifteen_seconds() {
        let r = router(Role::Client);
        let mut auto = AutoRole::new(1_000);
        assert!(!auto.due(15_999));
        assert!(auto.due(16_000));
        auto.step(&r, 16_000, || 0);
        assert!(!auto.due(30_999));
        assert!(auto.due(31_000));
    }

    #[test]
    fn a_relay_that_hears_no_repeater_stays_a_relay() {
        let r = router(Role::Relay);
        let mut auto = AutoRole::new(0);
        assert_eq!(auto.step(&r, 600_000, || 0), None);
    }
}
