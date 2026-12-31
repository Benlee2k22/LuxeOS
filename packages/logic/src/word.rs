//! The game Letters: find a word before the tries run out.

use alloc::string::String;
use alloc::vec::Vec;

pub const TRIES: usize = 8;

pub struct Game {
    word: String,
    /// Letters that were tried, in this order.
    pub tried: Vec<char>,
}

impl Game {
    /// `word` has only the letters from a to z.
    pub fn new(word: &str) -> Self {
        Self { word: word.to_ascii_lowercase(), tried: Vec::new() }
    }

    pub fn try_letter(&mut self, letter: char) {
        let letter = letter.to_ascii_lowercase();
        if letter.is_ascii_lowercase() && !self.tried.contains(&letter) && !self.is_over() {
            self.tried.push(letter);
        }
    }

    pub fn is_in_word(&self, letter: char) -> bool {
        self.word.contains(letter)
    }

    pub fn tries_left(&self) -> usize {
        TRIES.saturating_sub(self.tried.iter().filter(|&&c| !self.is_in_word(c)).count())
    }

    pub fn is_won(&self) -> bool {
        self.word.chars().all(|c| self.tried.contains(&c))
    }

    pub fn is_over(&self) -> bool {
        self.is_won() || self.tries_left() == 0
    }

    /// The word with a line for every letter that is still unknown. At the end,
    /// all of them show.
    pub fn shown(&self) -> String {
        let is_over = self.is_over();
        let letter = |c: char| {
            let is_known = is_over || self.tried.contains(&c);
            if is_known { c.to_ascii_uppercase() } else { '_' }
        };
        let letters: Vec<String> = self.word.chars().map(|c| String::from(letter(c))).collect();
        letters.join(" ")
    }
}

/// The words of a list that fit the game.
pub fn good_words(list: &str) -> Vec<&str> {
    let is_good = |word: &&str| {
        (4..=12).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_lowercase())
    };
    list.lines().map(str::trim).filter(is_good).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_can_be_found_and_missed() {
        let mut game = Game::new("Window");
        "wi".chars().for_each(|c| game.try_letter(c));
        assert_eq!((game.shown().as_str(), game.tries_left()), ("W I _ _ _ W", TRIES));
        "WndO!".chars().for_each(|c| game.try_letter(c));
        assert!(game.is_won() && game.is_over());
        game.try_letter('x');
        assert_eq!(game.tried.len(), 5);

        let mut game = Game::new("window");
        "abcefghjklm".chars().for_each(|c| game.try_letter(c));
        assert!(game.is_over() && !game.is_won());
        assert_eq!((game.tried.len(), game.shown().as_str()), (TRIES, "W I N D O W"));
    }

    #[test]
    fn the_list_of_words_is_good() {
        let list = include_str!("../../english-words/files/words.txt");
        let words = good_words(list);
        assert!(words.len() >= 400, "{}", words.len());
        assert_eq!(words.len(), list.lines().count());
        assert!(words.windows(2).all(|pair| pair[0] < pair[1]), "in order, and none twice");
    }
}
