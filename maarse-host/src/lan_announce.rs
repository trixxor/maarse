//! Tells the local network that this computer runs Må:rse, so a phone can find it without anyone typing an
//! address (mDNS / DNS-SD, service `_maarse._tcp`).
//!
//! Only the name of the computer, the port and the version are announced: no key, no account, no address of a
//! person. Finding the computer does not let anyone in; a device still needs the pairing code (see clients.rs).
//! Not built for Android: the phone does not offer itself to other phones.

use std::net::SocketAddr;

/// The service type the phone looks for.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub const SERVICE: &str = "_maarse._tcp.local.";

#[cfg_attr(target_os = "android", allow(dead_code))]
/// The computer's name as a person knows it (the name of the computer, else a plain fallback).
pub fn computer_name() -> String {
    ["COMPUTERNAME", "HOSTNAME", "NAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "Maarse computer".into())
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::*;
    use std::sync::Mutex;

    /// Kept alive for as long as the program runs: dropping the daemon would stop the announcement.
    static DAEMON: Mutex<Option<mdns_sd::ServiceDaemon>> = Mutex::new(None);

    /// A DNS label: letters, digits and hyphens.
    fn host_label(name: &str) -> String {
        let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let s = s.trim_matches('-');
        if s.is_empty() { "maarse".into() } else { s.to_string() }
    }

    pub fn start(addr: SocketAddr) -> Result<(), String> {
        let name = computer_name();
        let daemon = mdns_sd::ServiceDaemon::new().map_err(|e| e.to_string())?;
        let host = format!("{}.local.", host_label(&name));
        let props = [("version", env!("CARGO_PKG_VERSION"))];
        let info = mdns_sd::ServiceInfo::new(SERVICE, &name, &host, "", addr.port(), &props[..])
            .map_err(|e| e.to_string())?
            .enable_addr_auto();
        daemon.register(info).map_err(|e| e.to_string())?;
        *DAEMON.lock().unwrap_or_else(|e| e.into_inner()) = Some(daemon);
        Ok(())
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::*;
    pub fn start(_addr: SocketAddr) -> Result<(), String> {
        Ok(())
    }
}

/// Starts announcing the web client listening on `addr`. An error is reported, never fatal: the computer works
/// without it, and the phone can still link with the QR code.
pub fn start(addr: SocketAddr) -> Result<(), String> {
    imp::start(addr)
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    /// Needs a network with multicast (a laptop on Wi-Fi or a cable): run it by hand with
    /// `cargo test -p maarse-host lan_announce -- --ignored`.
    #[test]
    #[ignore = "needs a network with multicast"]
    fn the_announcement_can_be_found_again() {
        let addr: SocketAddr = "0.0.0.0:48123".parse().unwrap();
        start(addr).unwrap();
        let browser = mdns_sd::ServiceDaemon::new().unwrap();
        let rx = browser.browse(SERVICE).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            if let Ok(mdns_sd::ServiceEvent::ServiceResolved(info)) = rx.recv_timeout(left) {
                if info.get_port() == 48123 {
                    assert!(!info.get_addresses().is_empty(), "no address announced");
                    assert!(info.get_property_val_str("version").is_some());
                    return;
                }
            }
        }
        panic!("the announcement was not found within 10 seconds");
    }
}
