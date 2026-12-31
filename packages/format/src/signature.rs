//! Signatures with Ed25519, from the `ed25519-dalek` library.

use alloc::string::String;
use alloc::vec::Vec;

use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};

use crate::{from_hex, to_hex};

const PUBLIC: &str = "luxe-key ";
const SECRET: &str = "luxe-secret-key ";
/// What is signed starts with its purpose, so that a signature for one thing
/// is worth nothing for another.
const INDEX: &[u8] = b"Luxe OS index\n";
pub(crate) const PACKAGE: &[u8] = b"Luxe OS package\n";
pub(crate) const LENGTH: usize = 64;

/// A key that checks signatures.
#[derive(Clone, Debug)]
pub struct Key(VerifyingKey);

impl Key {
    /// Finds the key in a text. Other lines explain it.
    pub fn parse(text: &str) -> Option<Self> {
        let line = text.lines().find_map(|line| line.strip_prefix(PUBLIC))?;
        let key = VerifyingKey::from_bytes(&from_hex(line.trim())?).ok()?;
        // Such a key would accept forged signatures.
        (!key.is_weak()).then_some(Self(key))
    }

    /// The first letters of the key, for people.
    pub fn name(&self) -> String {
        to_hex(&self.0.as_bytes()[..6])
    }

    pub(crate) fn accepts(&self, purpose: &[u8], message: &[u8], signature: &[u8]) -> bool {
        let Ok(signature) = Signature::from_slice(signature) else { return false };
        self.0.verify_strict(&[purpose, message].concat(), &signature).is_ok()
    }
}

/// The secret half of a key. Whoever has it can publish packages.
pub struct Signer(SigningKey);

impl Signer {
    pub fn new(secret: [u8; 32]) -> Self {
        Self(SigningKey::from_bytes(&secret))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let line = text.lines().find_map(|line| line.strip_prefix(SECRET))?;
        Some(Self::new(from_hex(line.trim())?))
    }

    pub fn secret_text(&self) -> String {
        alloc::format!("{SECRET}{}\n", to_hex(self.0.as_bytes()))
    }

    pub fn public_text(&self) -> String {
        alloc::format!("{PUBLIC}{}\n", to_hex(self.0.verifying_key().as_bytes()))
    }

    pub(crate) fn sign(&self, purpose: &[u8], message: &[u8]) -> [u8; LENGTH] {
        self.0.sign(&[purpose, message].concat()).to_bytes()
    }
}

/// Puts a signature in front of an index.
pub fn seal_text(text: &str, signer: &Signer) -> Vec<u8> {
    [&signer.sign(INDEX, text.as_bytes())[..], text.as_bytes()].concat()
}

/// Returns the text of an index if one of the keys has signed it.
pub fn open_text<'a>(file: &'a [u8], keys: &[Key]) -> Option<&'a str> {
    let (signature, text) = file.split_at_checked(LENGTH)?;
    let is_good = keys.iter().any(|key| key.accepts(INDEX, text, signature));
    if is_good { core::str::from_utf8(text).ok() } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_key_opens_an_index() {
        let signer = Signer::new([5; 32]);
        let key = Key::parse(&format!("The key of a test.\n{}", signer.public_text())).unwrap();
        let other = Key::parse(&Signer::new([6; 32]).public_text()).unwrap();
        let file = seal_text("some text", &signer);
        assert_eq!(open_text(&file, &[other.clone(), key.clone()]), Some("some text"));
        assert_eq!(open_text(&file, &[other]), None);
        assert_eq!(open_text(&file, &[]), None);
        for index in 0..file.len() {
            let mut bad = file.clone();
            bad[index] ^= 1;
            assert_eq!(open_text(&bad, core::slice::from_ref(&key)), None, "{index}");
        }
        assert_eq!(open_text(&file[..60], &[key]), None);
        let again = Signer::parse(&signer.secret_text()).unwrap();
        assert_eq!(again.public_text(), signer.public_text());
    }

    #[test]
    fn weak_keys_are_refused() {
        // The neutral element of the curve.
        let mut weak = [0; 32];
        weak[0] = 1;
        assert!(Key::parse(&format!("{PUBLIC}{}", to_hex(&weak))).is_none());
        assert!(Key::parse("luxe-key 12").is_none());
    }
}
