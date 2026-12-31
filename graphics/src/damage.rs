use alloc::vec::Vec;

use crate::Rect;

/// More parts than this cost more than they save.
const MOST: usize = 12;

/// The parts of a picture that have to be drawn again.
#[derive(Clone, Debug, Default)]
pub struct Damage {
    parts: Vec<Rect>,
}

impl Damage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn parts(&self) -> &[Rect] {
        &self.parts
    }

    pub fn take(&mut self) -> Self {
        core::mem::take(self)
    }

    /// Adds an area. Areas that overlap or lie close together become one.
    pub fn add(&mut self, area: Rect) {
        if area.is_empty() {
            return;
        }
        let mut new = area;
        // A larger area can touch others, so start again after each change.
        while let Some(index) = self.parts.iter().position(|part| is_worth_joining(*part, new)) {
            new = new.union(self.parts.swap_remove(index));
        }
        self.parts.push(new);
        if self.parts.len() > MOST {
            // Join the two that waste the least.
            let mut best = (i64::MAX, 0, 1);
            for a in 0..self.parts.len() {
                for b in a + 1..self.parts.len() {
                    best = best.min((waste(self.parts[a], self.parts[b]), a, b));
                }
            }
            let second = self.parts.swap_remove(best.2);
            let first = self.parts.swap_remove(best.1);
            self.add(first.union(second));
        }
    }

    pub fn add_all(&mut self, other: &Damage) {
        other.parts.iter().for_each(|&part| self.add(part));
    }
}

fn size(area: Rect) -> i64 {
    i64::from(area.width) * i64::from(area.height)
}

/// Pixels that are drawn without need if two areas become one.
fn waste(a: Rect, b: Rect) -> i64 {
    size(a.union(b)) - size(a) - size(b)
}

fn is_worth_joining(a: Rect, b: Rect) -> bool {
    // Parts never overlap, or pixels would be drawn twice.
    !a.intersect(b).is_empty() || waste(a, b) < 2000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_cover_everything_and_never_overlap() {
        let mut random = 5u64;
        for _ in 0..300 {
            let mut damage = Damage::new();
            let mut added = Vec::new();
            for _ in 0..40 {
                random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let value = (random >> 20) as i32 & 0x7fff_ffff;
                let area = Rect::new(value % 900, value / 900 % 700, value % 97, value / 7 % 89);
                damage.add(area);
                added.push(area);
            }
            let parts = damage.parts();
            assert!(parts.len() <= MOST);
            for area in added.iter().filter(|area| !area.is_empty()) {
                assert!(parts.iter().any(|part| part.contains_rect(*area)));
            }
            for (index, a) in parts.iter().enumerate() {
                assert!(parts[index + 1..].iter().all(|b| a.intersect(*b).is_empty()));
            }
        }
    }

    #[test]
    fn distant_parts_stay_apart() {
        let mut damage = Damage::new();
        damage.add(Rect::new(0, 0, 10, 10));
        damage.add(Rect::new(500, 500, 10, 10));
        damage.add(Rect::new(12, 0, 10, 10));
        assert_eq!(damage.parts().len(), 2);
    }
}
