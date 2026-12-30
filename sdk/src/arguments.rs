use luxe_abi::LONGEST_ARGUMENTS;

/// The text that followed the name of the program.
pub struct Arguments {
    bytes: [u8; LONGEST_ARGUMENTS],
    /// The part that has not been taken yet.
    start: usize,
    end: usize,
}

impl Arguments {
    pub fn get() -> Self {
        let mut bytes = [0; LONGEST_ARGUMENTS];
        let values = [bytes.as_mut_ptr() as u64, bytes.len() as u64, 0, 0];
        // SAFETY: the kernel only writes into the buffer.
        let end = unsafe { crate::call(luxe_abi::ARGUMENTS, values) }.unwrap_or(0) as usize;
        Self { bytes, start: 0, end }
    }

    /// Everything that is left.
    pub fn rest(&self) -> &str {
        self.text(self.start, self.end)
    }

    fn text(&self, start: usize, end: usize) -> &str {
        core::str::from_utf8(&self.bytes[start..end]).unwrap_or("")
    }

    /// Takes the next word. Quotation marks keep words together, as in
    /// `"Shopping list.txt"`.
    pub fn next_word(&mut self) -> Option<&str> {
        let find = |from: usize, mark: fn(u8) -> bool| {
            self.bytes[from..self.end].iter().position(|&b| mark(b)).map_or(self.end, |i| from + i)
        };
        let begin = find(self.start, |b| b != b' ');
        if begin == self.end {
            return None;
        }
        let (begin, end) = if self.bytes[begin] == b'"' {
            (begin + 1, find(begin + 1, |b| b == b'"'))
        } else {
            (begin, find(begin, |b| b == b' '))
        };
        // Skip the space or the quotation mark, and a space behind that.
        let next = (end + 1).min(self.end);
        self.start = find(next, |b| b != b' ');
        Some(self.text(begin, end))
    }

    /// Takes the next word as a number.
    pub fn next_number(&mut self) -> Option<u64> {
        self.next_word()?.parse().ok()
    }
}
