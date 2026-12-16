//! A box anyone holding a public key can lock and only its owner can open.
//! A sensor node locks its readings with it before a server keeps them.
//!
//! ```text
//! box = ephemeral X25519 public key (32) | ChaCha20-Poly1305 ciphertext | tag (16)
//! ```

use crate::seal::CryptoError;
use chacha20poly1305::aead::AeadInPlace;
use chacha20poly1305::{ChaCha20Poly1305, Key, KeyInit, Nonce, Tag};
use x25519_dalek::{PublicKey, StaticSecret};

pub const OVERHEAD: usize = 32 + 16;

/// The public half to give to whoever writes.
pub fn public_key(secret: &[u8; 32]) -> [u8; 32] {
    PublicKey::from(&StaticSecret::from(*secret)).to_bytes()
}

fn box_key(shared: &[u8; 32], ephemeral: &[u8; 32], public: &[u8; 32]) -> [u8; 32] {
    let mut info = [0u8; 64];
    info[..32].copy_from_slice(ephemeral);
    info[32..].copy_from_slice(public);
    let mut key = [0u8; 32];
    let _ = hkdf::Hkdf::<sha2::Sha256>::new(Some(b"maarse/sealed-box/v1"), shared).expand(&info, &mut key);
    key
}

/// Locks `msg` for `public`. Returns the length of the box.
pub fn seal(public: &[u8; 32], rng: &mut impl rand_core::CryptoRngCore, msg: &[u8], out: &mut [u8]) -> Result<usize, CryptoError> {
    let total = msg.len() + OVERHEAD;
    let out = out.get_mut(..total).ok_or(CryptoError::BufferTooSmall)?;
    let secret = x25519_dalek::EphemeralSecret::random_from_rng(rng);
    let ephemeral = PublicKey::from(&secret).to_bytes();
    let shared = secret.diffie_hellman(&PublicKey::from(*public));
    if !shared.was_contributory() {
        return Err(CryptoError::Malformed);
    }
    // A new key for every box, so the nonce never repeats under one.
    let key = box_key(shared.as_bytes(), &ephemeral, public);
    let (head, rest) = out.split_at_mut(32);
    head.copy_from_slice(&ephemeral);
    let (body, tag) = rest.split_at_mut(msg.len());
    body.copy_from_slice(msg);
    let t = ChaCha20Poly1305::new(Key::from_slice(&key))
        .encrypt_in_place_detached(Nonce::from_slice(&[0u8; 12]), &[], body)
        .map_err(|_| CryptoError::Malformed)?;
    tag.copy_from_slice(&t);
    Ok(total)
}

/// Opens a box. Returns the length of what was in it.
pub fn open(secret: &[u8; 32], sealed: &[u8], out: &mut [u8]) -> Result<usize, CryptoError> {
    let n = sealed.len().checked_sub(OVERHEAD).ok_or(CryptoError::Malformed)?;
    let out = out.get_mut(..n).ok_or(CryptoError::BufferTooSmall)?;
    let ephemeral: [u8; 32] = sealed[..32].try_into().map_err(|_| CryptoError::Malformed)?;
    let secret = StaticSecret::from(*secret);
    let shared = secret.diffie_hellman(&PublicKey::from(ephemeral));
    if !shared.was_contributory() {
        return Err(CryptoError::Decrypt);
    }
    let key = box_key(shared.as_bytes(), &ephemeral, &PublicKey::from(&secret).to_bytes());
    out.copy_from_slice(&sealed[32..32 + n]);
    ChaCha20Poly1305::new(Key::from_slice(&key))
        .decrypt_in_place_detached(Nonce::from_slice(&[0u8; 12]), &[], out, Tag::from_slice(&sealed[32 + n..]))
        .map_err(|_| CryptoError::Decrypt)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_secret_opens_the_box() {
        let secret = [7u8; 32];
        let (mut sealed, mut plain) = ([0u8; 128], [0u8; 64]);
        let n = seal(&public_key(&secret), &mut rand_core::OsRng, b"21.5 degrees", &mut sealed).unwrap();
        assert_eq!(n, 12 + OVERHEAD);
        assert_eq!(open(&secret, &sealed[..n], &mut plain).unwrap(), 12);
        assert_eq!(&plain[..12], b"21.5 degrees");
        assert!(open(&[8u8; 32], &sealed[..n], &mut plain).is_err());
        sealed[40] ^= 1;
        assert!(open(&secret, &sealed[..n], &mut plain).is_err());
    }
}
