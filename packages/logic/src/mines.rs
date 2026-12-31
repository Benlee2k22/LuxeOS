//! The board of the game Mines.

use alloc::vec;
use alloc::vec::Vec;

use crate::Chance;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub is_mine: bool,
    pub is_open: bool,
    pub is_marked: bool,
    /// Mines next to it.
    pub count: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing is open yet, and the mines have no place.
    New,
    Playing,
    Won,
    Lost,
}

pub struct Board {
    pub width: usize,
    pub height: usize,
    pub mines: usize,
    pub state: State,
    fields: Vec<Field>,
}

impl Board {
    pub fn new(width: usize, height: usize, mines: usize) -> Self {
        let fields = vec![Field::default(); width * height];
        // The first field and those around it stay free.
        let mines = mines.min((width * height).saturating_sub(9));
        Self { width, height, mines, state: State::New, fields }
    }

    pub fn field(&self, x: usize, y: usize) -> Field {
        self.fields[y * self.width + x]
    }

    /// Mines that have no mark yet. Less than 0 with too many marks.
    pub fn left(&self) -> i32 {
        self.mines as i32 - self.fields.iter().filter(|field| field.is_marked).count() as i32
    }

    fn around(&self, x: usize, y: usize) -> impl Iterator<Item = (usize, usize)> + use<> {
        let (width, height) = (self.width, self.height);
        let rows = y.saturating_sub(1)..(y + 2).min(height);
        rows.flat_map(move |row| {
            (x.saturating_sub(1)..(x + 2).min(width)).map(move |column| (column, row))
        })
        .filter(move |place| *place != (x, y))
    }

    fn place_mines(&mut self, x: usize, y: usize, chance: &mut Chance) {
        let near: Vec<_> = self.around(x, y).chain([(x, y)]).collect();
        let mut free: Vec<usize> = (0..self.fields.len())
            .filter(|index| !near.contains(&(index % self.width, index / self.width)))
            .collect();
        for _ in 0..self.mines {
            let index = free.swap_remove(chance.below(free.len()));
            self.fields[index].is_mine = true;
        }
        for index in 0..self.fields.len() {
            let places = self.around(index % self.width, index / self.width);
            let count = places.filter(|&(x, y)| self.field(x, y).is_mine).count();
            self.fields[index].count = count as u8;
        }
        self.state = State::Playing;
    }

    /// Opens a field. On an open one with enough marks around it, opens all
    /// others next to it.
    pub fn open(&mut self, x: usize, y: usize, chance: &mut Chance) {
        if matches!(self.state, State::Won | State::Lost) || self.field(x, y).is_marked {
            return;
        }
        if self.state == State::New {
            self.place_mines(x, y, chance);
        }
        let field = self.field(x, y);
        let mut waiting = vec![(x, y)];
        if field.is_open {
            let marks = self.around(x, y).filter(|&(x, y)| self.field(x, y).is_marked).count();
            if marks != usize::from(field.count) {
                return;
            }
            waiting = self.around(x, y).collect();
        }
        while let Some((x, y)) = waiting.pop() {
            let field = &mut self.fields[y * self.width + x];
            if field.is_open || field.is_marked {
                continue;
            }
            field.is_open = true;
            if field.is_mine {
                self.state = State::Lost;
            } else if field.count == 0 {
                waiting.extend(self.around(x, y));
            }
        }
        if self.state == State::Playing && self.fields.iter().all(|f| f.is_open != f.is_mine) {
            self.state = State::Won;
            self.fields.iter_mut().for_each(|field| field.is_marked = field.is_mine);
        }
    }

    pub fn mark(&mut self, x: usize, y: usize) {
        let field = &mut self.fields[y * self.width + x];
        if matches!(self.state, State::New | State::Playing) && !field.is_open {
            field.is_marked = !field.is_marked;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_can_be_won_and_the_first_field_is_free() {
        for start in 0..300 {
            let mut chance = Chance::new(start);
            let mut board = Board::new(30, 16, 99);
            let (x, y) = (chance.below(30), chance.below(16));
            board.open(x, y, &mut chance);
            assert_eq!(board.field(x, y).count, 0);
            assert_eq!(board.fields.iter().filter(|f| f.is_mine).count(), 99);
            for index in 0..30 * 16 {
                let (x, y) = (index % 30, index / 30);
                if !board.field(x, y).is_mine {
                    assert_ne!(board.state, State::Lost);
                    board.open(x, y, &mut chance);
                }
            }
            assert_eq!((board.state, board.left()), (State::Won, 0));
        }
    }

    #[test]
    fn marks_protect_and_numbers_open_the_rest() {
        let mut chance = Chance::new(1);
        let mut board = Board::new(9, 9, 10);
        board.open(4, 4, &mut chance);
        let is_number = |i: &usize| {
            let field = board.fields[*i];
            field.is_open && field.count > 0
        };
        let index = (0..81).find(is_number).unwrap();
        let (x, y) = (index % 9, index / 9);
        // Without marks nothing happens.
        let open = |board: &Board| board.fields.iter().filter(|f| f.is_open).count();
        let before = open(&board);
        board.open(x, y, &mut chance);
        assert_eq!(open(&board), before);
        for (x, y) in board.around(x, y).collect::<Vec<_>>() {
            if board.field(x, y).is_mine {
                board.mark(x, y);
                board.open(x, y, &mut chance);
            }
        }
        board.open(x, y, &mut chance);
        assert_ne!(board.state, State::Lost);
        assert!(
            board.around(x, y).all(|(x, y)| board.field(x, y).is_open != board.field(x, y).is_mine)
        );
        // Opening a mine ends the game.
        let mine = (0..81).find(|&i| board.fields[i].is_mine && !board.fields[i].is_marked);
        if let Some(mine) = mine {
            board.open(mine % 9, mine / 9, &mut chance);
            assert_eq!(board.state, State::Lost);
            let before = open(&board);
            board.open(0, 0, &mut chance);
            assert_eq!(open(&board), before);
        }
    }
}
