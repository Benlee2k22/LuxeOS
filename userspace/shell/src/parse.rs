//! Command lines.
//!
//! `"` keeps words together, and `""` inside of quotes is one quotation mark.
//! `|` connects programs, `>`, `>>` and `<` use files, `&` runs in the
//! background and `;` separates commands.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    /// It has a `*` or `?` outside of quotes, so it stands for several names.
    pub pattern: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub path: String,
    /// Add to the end instead of replacing the contents.
    pub append: bool,
}

/// One program with its arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stage {
    pub name: String,
    pub arguments: Vec<Word>,
    pub input: Option<String>,
    pub output: Option<Output>,
}

/// Programs that run at the same time, each reading what the last one writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub stages: Vec<Stage>,
    pub background: bool,
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(Word),
    Pipe,
    Input,
    Output { append: bool },
    Background,
    Next,
}

const OPERATORS: [char; 5] = ['|', '<', '>', '&', ';'];

fn tokens(line: &str) -> Result<Vec<Token>, &'static str> {
    let mut found = Vec::new();
    let mut rest = line.chars().peekable();
    while let Some(&c) = rest.peek() {
        if c.is_whitespace() {
            rest.next();
            continue;
        }
        if OPERATORS.contains(&c) {
            rest.next();
            found.push(match c {
                '|' => Token::Pipe,
                '<' => Token::Input,
                '&' => Token::Background,
                ';' => Token::Next,
                _ => Token::Output { append: rest.next_if_eq(&'>').is_some() },
            });
            continue;
        }
        let mut word = Word::default();
        let mut inside = false;
        while let Some(&c) = rest.peek() {
            if !inside && (c.is_whitespace() || OPERATORS.contains(&c)) {
                break;
            }
            rest.next();
            if c != '"' {
                word.pattern |= !inside && matches!(c, '*' | '?');
                word.text.push(c);
            } else if inside && rest.next_if_eq(&'"').is_some() {
                word.text.push('"');
            } else {
                inside = !inside;
            }
        }
        if inside {
            return Err("A quotation mark is missing at the end.");
        }
        found.push(Token::Word(word));
    }
    Ok(found)
}

/// Splits a line into jobs. Errors are sentences for the person.
pub fn parse(line: &str) -> Result<Vec<Job>, &'static str> {
    const NO_FILE: &str = "The name of a file is missing after < or >.";
    const NO_COMMAND: &str = "A command is missing next to | or &.";
    let mut jobs = Vec::new();
    let mut stages: Vec<Stage> = Vec::new();
    let mut stage: Option<Stage> = None;
    let mut rest = tokens(line)?.into_iter();
    loop {
        let token = rest.next();
        match token {
            Some(Token::Word(word)) => match &mut stage {
                Some(stage) if !stage.name.is_empty() => stage.arguments.push(word),
                Some(stage) => stage.name = word.text,
                None => stage = Some(Stage { name: word.text, ..Stage::default() }),
            },
            Some(Token::Input) => {
                let Some(Token::Word(word)) = rest.next() else { return Err(NO_FILE) };
                stage.get_or_insert_default().input = Some(word.text);
            }
            Some(Token::Output { append }) => {
                let Some(Token::Word(word)) = rest.next() else { return Err(NO_FILE) };
                stage.get_or_insert_default().output = Some(Output { path: word.text, append });
            }
            Some(Token::Pipe) => {
                stages.push(stage.take().filter(|s| !s.name.is_empty()).ok_or(NO_COMMAND)?);
            }
            Some(Token::Background | Token::Next) | None => {
                let background = token == Some(Token::Background);
                match stage.take() {
                    Some(stage) if stage.name.is_empty() => return Err("A command is missing."),
                    Some(stage) => stages.push(stage),
                    None if background || !stages.is_empty() => return Err(NO_COMMAND),
                    None => {}
                }
                if !stages.is_empty() {
                    jobs.push(Job { stages: core::mem::take(&mut stages), background });
                }
                if token.is_none() {
                    return Ok(jobs);
                }
            }
        }
    }
}

/// Writes a word so that it is read back as one.
fn quote(word: &str, into: &mut String) {
    let plain = !word.is_empty()
        && !word.contains(|c: char| c.is_whitespace() || c == '"' || OPERATORS.contains(&c));
    if plain {
        into.push_str(word);
        return;
    }
    into.push('"');
    for c in word.chars() {
        if c == '"' {
            into.push('"');
        }
        into.push(c);
    }
    into.push('"');
}

/// Puts words together, with quotes where they are needed.
pub fn join<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    let mut text = String::new();
    for (index, word) in words.into_iter().enumerate() {
        if index > 0 {
            text.push(' ');
        }
        quote(word, &mut text);
    }
    text
}

/// Finds the word at the end of an unfinished line: where it starts in bytes,
/// what it says without quotes, and whether it is the name of a command.
pub fn word_before(line: &str) -> (usize, String, bool) {
    let mut start = 0;
    let mut word = String::new();
    let mut inside = false;
    // The next word names a command.
    let mut command = true;
    // The current word has begun.
    let mut begun = false;
    for (at, c) in line.char_indices() {
        if !inside && (c.is_whitespace() || OPERATORS.contains(&c)) {
            if begun {
                command = false;
            }
            match c {
                '|' | ';' | '&' => command = true,
                '<' | '>' => command = false,
                _ => {}
            }
            (start, begun) = (at + c.len_utf8(), false);
            word.clear();
            continue;
        }
        begun = true;
        if c == '"' {
            inside = !inside;
        } else {
            word.push(c);
        }
    }
    (start, word, command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(stage: &Stage) -> Vec<&str> {
        stage.arguments.iter().map(|word| word.text.as_str()).collect()
    }

    #[test]
    fn words_and_quotes() {
        let jobs = parse(r#"  write "My list.txt" say ""hi"" a"b c"d "" "x""y" "#).unwrap();
        let stage = &jobs[0].stages[0];
        assert_eq!(stage.name, "write");
        assert_eq!(words(stage), ["My list.txt", "say", "hi", "ab cd", "", "x\"y"]);
        assert_eq!(parse("a \"b"), Err("A quotation mark is missing at the end."));
        assert_eq!(parse("   "), Ok(Vec::new()));
    }

    #[test]
    fn patterns_are_outside_of_quotes() {
        let jobs = parse(r#"delete "My notes"/*.txt "a*" b?"#).unwrap();
        let patterns: Vec<_> = jobs[0].stages[0].arguments.iter().map(|w| w.pattern).collect();
        assert_eq!(patterns, [true, false, true]);
    }

    #[test]
    fn pipes_files_and_several_jobs() {
        let jobs = parse("list a|search b >>out.txt; <in count>out & date").unwrap();
        assert_eq!(jobs.len(), 3);
        assert_eq!(jobs[0].stages.len(), 2);
        let output = |path: &str, append| Some(Output { path: path.into(), append });
        assert_eq!(jobs[0].stages[1].output, output("out.txt", true));
        assert_eq!(jobs[1].stages[0].name, "count");
        assert_eq!(jobs[1].stages[0].input.as_deref(), Some("in"));
        assert_eq!(jobs[1].stages[0].output, output("out", false));
        assert_eq!((jobs[0].background, jobs[1].background), (false, true));
        for bad in ["| a", "a |", "a | | b", "a >", "a > | b", "&", "> x"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn joined_words_are_read_back() {
        let original = ["plain", "two words", "", "say \"hi\"", "a|b", "ä€"];
        let line = alloc::format!("x {}", join(original));
        assert_eq!(words(&parse(&line).unwrap()[0].stages[0]), original);
    }

    #[test]
    fn unfinished_words() {
        assert_eq!(word_before("li"), (0, "li".into(), true));
        assert_eq!(word_before("list "), (5, "".into(), false));
        assert_eq!(word_before("list \"My fo"), (5, "My fo".into(), false));
        assert_eq!(word_before("list | se"), (7, "se".into(), true));
        assert_eq!(word_before("list|se"), (5, "se".into(), true));
        assert_eq!(word_before("list >o"), (6, "o".into(), false));
    }
}
