use alloc::string::String;
use alloc::vec;

use luxe_abi::LONGEST_ARGUMENTS;

/// The text that followed the name of the program, word by word.
///
/// Quotation marks keep words together, as in `"Shopping list.txt"`. Inside of
/// them, `""` is one quotation mark.
pub struct Arguments {
    text: String,
    /// The part that has been taken, in bytes.
    taken: usize,
}

/// Returns the arguments of this program.
pub fn arguments() -> Arguments {
    let mut bytes = vec![0; LONGEST_ARGUMENTS];
    let values = [bytes.as_mut_ptr() as u64, bytes.len() as u64, 0, 0];
    // SAFETY: the kernel only writes into the buffer.
    let length = unsafe { crate::call(luxe_abi::ARGUMENTS, values) }.unwrap_or(0) as usize;
    bytes.truncate(length);
    Arguments { text: String::from_utf8(bytes).unwrap_or_default(), taken: 0 }
}

impl Iterator for Arguments {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        let rest = &self.text[self.taken..];
        let start = rest.find(|c: char| !c.is_whitespace())?;
        let mut word = String::new();
        let mut inside = false;
        let mut end = rest.len();
        let mut characters = rest[start..].char_indices().peekable();
        while let Some((at, c)) = characters.next() {
            if c.is_whitespace() && !inside {
                end = start + at;
                break;
            }
            if c != '"' {
                word.push(c);
            } else if inside && characters.next_if(|&(_, next)| next == '"').is_some() {
                word.push('"');
            } else {
                inside = !inside;
            }
        }
        self.taken += end;
        Some(word)
    }
}

impl Arguments {
    /// All words that are left, with one space between them.
    pub fn rest(self) -> String {
        let mut all = String::new();
        for word in self {
            if !all.is_empty() {
                all.push(' ');
            }
            all.push_str(&word);
        }
        all
    }
}
