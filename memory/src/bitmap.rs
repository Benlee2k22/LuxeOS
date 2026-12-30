/// Hands out numbered pages, using one bit of memory for each.
///
/// The kernel uses one of these for physical memory and one for its own
/// address space. For 16 GB of memory the bitmap takes 512 KB.
pub struct Bitmap<'a> {
    /// A set bit means that the page is in use.
    words: &'a mut [u64],
    pages: usize,
    free: usize,
    /// Where the next search starts. Everything before it was in use when it
    /// was last looked at, unless pages have been freed since.
    next: usize,
}

/// Some of the given pages were not in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAllocated;

const BITS: usize = u64::BITS as usize;

impl<'a> Bitmap<'a> {
    /// How many words a bitmap for `pages` pages needs.
    pub const fn words_for(pages: usize) -> usize {
        pages.div_ceil(BITS)
    }

    /// Starts with every page in use. Returns `None` if `words` is too short.
    pub fn new(words: &'a mut [u64], pages: usize) -> Option<Self> {
        let words = words.get_mut(..Self::words_for(pages))?;
        words.fill(u64::MAX);
        Some(Self { words, pages, free: 0, next: 0 })
    }

    pub fn free_pages(&self) -> usize {
        self.free
    }

    fn in_use(&self, page: usize) -> bool {
        self.words[page / BITS] & (1 << (page % BITS)) != 0
    }

    /// Calls `change` with each word in the range and the mask of its bits.
    fn for_words(&mut self, start: usize, count: usize, mut change: impl FnMut(&mut u64, u64)) {
        let mut page = start;
        let end = start + count;
        while page < end {
            let bit = page % BITS;
            let length = (BITS - bit).min(end - page);
            let mask = (u64::MAX >> (BITS - length)) << bit;
            change(&mut self.words[page / BITS], mask);
            page += length;
        }
    }

    /// Finds `count` neighbouring free pages and marks them as in use.
    pub fn allocate(&mut self, count: usize) -> Option<usize> {
        if count == 0 || count > self.free {
            return None;
        }
        let start = match self.find(count, self.next, self.pages) {
            Some(start) => start,
            // Overlap the first search, so no run across `next` is missed.
            None => self.find(count, 0, (self.next + count - 1).min(self.pages))?,
        };
        self.for_words(start, count, |word, mask| *word |= mask);
        self.free -= count;
        self.next = start + count;
        Some(start)
    }

    fn find(&self, count: usize, from: usize, to: usize) -> Option<usize> {
        let mut page = from;
        let mut run = 0;
        while page < to {
            // Skip 64 used pages at a time.
            if page.is_multiple_of(BITS) && self.words[page / BITS] == u64::MAX {
                run = 0;
                page += BITS;
                continue;
            }
            run = if self.in_use(page) { 0 } else { run + 1 };
            page += 1;
            if run == count {
                return Some(page - count);
            }
        }
        None
    }

    /// Gives pages back. Changes nothing if any of them was not in use.
    pub fn free(&mut self, start: usize, count: usize) -> Result<(), NotAllocated> {
        if start.checked_add(count).is_none_or(|end| end > self.pages) {
            return Err(NotAllocated);
        }
        let mut all_used = true;
        self.for_words(start, count, |word, mask| all_used &= *word & mask == mask);
        if !all_used {
            return Err(NotAllocated);
        }
        self.for_words(start, count, |word, mask| *word &= !mask);
        self.free += count;
        // Reusing low pages first keeps large free areas in one piece.
        self.next = self.next.min(start);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_out_every_page_once() {
        let mut words = [0; 3];
        let mut map = Bitmap::new(&mut words, 130).unwrap();
        assert_eq!(map.allocate(1), None);
        map.free(0, 130).unwrap();
        let mut seen = [false; 130];
        while let Some(page) = map.allocate(1) {
            assert!(!core::mem::replace(&mut seen[page], true));
        }
        assert!(seen.iter().all(|&s| s));
        assert_eq!(map.free_pages(), 0);
    }

    #[test]
    fn finds_runs_across_words_and_behind_the_start() {
        let mut words = [0; 4];
        let mut map = Bitmap::new(&mut words, 256).unwrap();
        map.free(60, 10).unwrap();
        map.free(200, 5).unwrap();
        assert_eq!(map.allocate(11), None);
        assert_eq!(map.allocate(3), Some(60));
        assert_eq!(map.allocate(5), Some(63));
        assert_eq!(map.allocate(5), Some(200));
        assert_eq!(map.allocate(2), Some(68));
        assert_eq!(map.free_pages(), 0);
    }

    #[test]
    fn wrong_frees_are_refused() {
        let mut words = [0; 2];
        let mut map = Bitmap::new(&mut words, 100).unwrap();
        map.free(10, 5).unwrap();
        assert_eq!(map.free(10, 5), Err(NotAllocated));
        assert_eq!(map.free(8, 3), Err(NotAllocated));
        assert_eq!(map.free(99, 2), Err(NotAllocated));
        assert_eq!(map.free(usize::MAX, 2), Err(NotAllocated));
        assert_eq!(map.free_pages(), 5);
    }

    #[test]
    fn random_use_matches_a_simple_model() {
        const PAGES: usize = 500;
        let mut words = [0; Bitmap::words_for(PAGES)];
        let mut map = Bitmap::new(&mut words, PAGES).unwrap();
        map.free(0, PAGES).unwrap();
        let mut model = [false; PAGES];
        let mut live = Vec::new();
        let mut random = 12345u64;
        for _ in 0..20_000 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let value = (random >> 33) as usize;
            if value % 5 < 3 {
                let count = value / 5 % 9 + 1;
                match map.allocate(count) {
                    Some(start) => {
                        assert!(model[start..start + count].iter().all(|used| !used));
                        model[start..start + count].fill(true);
                        live.push((start, count));
                    }
                    None => assert!(!model.windows(count).any(|w| w.iter().all(|used| !used))),
                }
            } else if !live.is_empty() {
                let (start, count) = live.swap_remove(value / 5 % live.len());
                map.free(start, count).unwrap();
                model[start..start + count].fill(false);
            }
            assert_eq!(map.free_pages(), model.iter().filter(|used| !**used).count());
        }
    }
}
