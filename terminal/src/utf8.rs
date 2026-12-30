/// Decodes UTF-8 that arrives one byte at a time.
#[derive(Default)]
pub struct Utf8 {
    bytes: [u8; 4],
    length: usize,
}

impl Utf8 {
    /// Takes the next byte. Returns the characters that are complete now.
    /// Broken ones become `�`, after which the byte itself may be a character.
    pub fn push(&mut self, byte: u8) -> (Option<char>, Option<char>) {
        const BROKEN: Option<char> = Some(char::REPLACEMENT_CHARACTER);
        self.bytes[self.length] = byte;
        self.length += 1;
        match core::str::from_utf8(&self.bytes[..self.length]) {
            Ok(text) => {
                let c = text.chars().next();
                self.length = 0;
                (c, None)
            }
            // More bytes are missing.
            Err(e) if e.error_len().is_none() => (None, None),
            Err(_) if self.length == 1 => {
                self.length = 0;
                (BROKEN, None)
            }
            Err(_) => {
                self.length = 0;
                (BROKEN, self.push(byte).0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> String {
        let mut utf8 = Utf8::default();
        bytes.iter().map(|&b| utf8.push(b)).flat_map(|(a, b)| [a, b]).flatten().collect()
    }

    #[test]
    fn whole_and_broken_characters() {
        assert_eq!(decode("aé€𝄞z".as_bytes()), "aé€𝄞z");
        assert_eq!(decode(b"a\xffb\xe2\x82c\xc3\xc3\xa9"), "a�b�c�é");
    }
}
