//! The signed objects as they were up to 0.9.22 ("v1"), read only, so that an
//! account made then can be carried over (see [`crate::person`] for today's).
//!
//! ```text
//! certificate  signed: "maarse/device/v1" | M address (16) | device address (16) | index (1)
//!              wire:   M public identity (64) | index (1) | signature (64)          = 129 bytes
//! device list  signed: "maarse/devlist/v1" | M address (16) | wire without the signature
//!              wire:   version (u32 LE) | count (1) | [address (16) | flags (1)]… | signature (64)
//!              flags:  bit 0 = removed
//! ```

use crate::{Identity, PublicIdentity, SIGNATURE_LEN};
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use maarse_core::Address;

pub const CERT_LEN: usize = 64 + 1 + SIGNATURE_LEN;

fn message(master: &Address, device: &Address, index: u8) -> [u8; 49] {
    let mut m = [0u8; 49];
    m[..16].copy_from_slice(b"maarse/device/v1");
    m[16..32].copy_from_slice(&master.0);
    m[32..48].copy_from_slice(&device.0);
    m[48] = index;
    m
}

/// An old certificate shown by `device`: the master it names and the index.
pub fn cert(device: &Address, b: &[u8]) -> Option<(PublicIdentity, u8)> {
    if b.len() != CERT_LEN {
        return None;
    }
    let master = PublicIdentity::from_bytes(&b[..64])?;
    let signature: [u8; SIGNATURE_LEN] = b[65..].try_into().ok()?;
    let key = VerifyingKey::from_bytes(&master.sign).ok()?;
    key.verify_strict(&message(&master.address(), device, b[64]), &Signature::from_bytes(&signature)).ok()?;
    Some((master, b[64]))
}

/// The version and the entries (address, removed) of an old device list. For
/// the account file, which only this device writes: the signature is not checked.
pub fn list_entries(b: &[u8]) -> Option<(u32, impl Iterator<Item = (Address, bool)> + '_)> {
    let version = u32::from_le_bytes(b.get(..4)?.try_into().ok()?);
    let entries = b.get(5..5 + 17 * *b.get(4)? as usize)?;
    Some((version, entries.chunks_exact(17).filter_map(|e| Some((Address::from_slice(&e[..16])?, e[16] & 1 != 0)))))
}

/// An old certificate, for tests of the carry-over.
pub fn issue_cert(master: &Identity, device: &Address, index: u8) -> [u8; CERT_LEN] {
    let public = master.public();
    let mut b = [0u8; CERT_LEN];
    b[..64].copy_from_slice(&public.to_bytes());
    b[64] = index;
    b[65..].copy_from_slice(&master.signing_key().sign(&message(&public.address(), device, index)).to_bytes());
    b
}
