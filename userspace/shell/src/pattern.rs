/// Whether a name fits a pattern. `*` stands for anything and `?` for one
/// character. Upper and lower case are the same.
pub fn matches(pattern: &str, name: &str) -> bool {
    let (mut rest, mut left) = (pattern.chars(), name.chars());
    // Where to go on if the last `*` has to cover one more character.
    let mut retry = None;
    loop {
        match (rest.next(), left.clone().next()) {
            (None, None) => return true,
            (Some('*'), _) => {
                retry = Some((rest.clone(), left.clone()));
                continue;
            }
            (Some(p), Some(c)) if p == '?' || p.to_lowercase().eq(c.to_lowercase()) => {
                left.next();
                continue;
            }
            _ => {}
        }
        let Some((after, mut from)) = retry.take() else { return false };
        if from.next().is_none() {
            return false;
        }
        retry = Some((after.clone(), from.clone()));
        (rest, left) = (after, from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        for (pattern, name) in
            [("*", ""), ("*.txt", "Note.TXT"), ("a*b*c", "aXbXbYc"), ("?é", "xÉ"), ("a", "A")]
        {
            assert!(matches(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [("", "a"), ("*.txt", "note.txt2"), ("?", ""), ("a*b", "acbc")] {
            assert!(!matches(pattern, name), "{pattern} {name}");
        }
    }
}
