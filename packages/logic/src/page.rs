//! Finds the text in a web page.

use alloc::string::String;
use alloc::vec::Vec;

/// Parts whose contents nobody reads.
const HIDDEN: [&str; 6] = ["script", "style", "head", "noscript", "svg", "template"];
/// These start a new line.
const BLOCKS: [&str; 24] = [
    "p",
    "div",
    "br",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "li",
    "ul",
    "ol",
    "tr",
    "table",
    "section",
    "article",
    "header",
    "footer",
    "nav",
    "main",
    "blockquote",
    "pre",
    "hr",
    "form",
];

const NAMES: [(&str, char); 14] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", ' '),
    ("copy", '©'),
    ("ndash", '–'),
    ("mdash", '—'),
    ("hellip", '…'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("ldquo", '“'),
    ("rdquo", '”'),
];

/// The character behind the `&` of a text, and the bytes that it takes.
fn special(text: &str) -> Option<(char, usize)> {
    let end = text.bytes().take(12).position(|b| b == b';')?;
    let name = &text[1..end];
    let number = name.strip_prefix('#').map(|number| match number.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => number.parse().ok(),
    });
    let c = match number {
        Some(number) => char::from_u32(number?)?,
        None => NAMES.iter().find(|(other, _)| *other == name)?.1,
    };
    Some((c, end + 1))
}

/// Finds text without looking at the case of letters.
fn find(text: &str, wanted: &str) -> Option<usize> {
    let wanted = wanted.as_bytes();
    text.as_bytes().windows(wanted.len()).position(|part| part.eq_ignore_ascii_case(wanted))
}

struct Writer {
    lines: Vec<String>,
}

impl Writer {
    fn add(&mut self, c: char) {
        let c = if c.is_whitespace() { ' ' } else { c };
        // Control characters could play tricks in the terminal.
        if c.is_control() {
            return;
        }
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        if let Some(line) = self.lines.last_mut()
            && !(c == ' ' && (line.is_empty() || line.ends_with(' ')))
        {
            line.push(c);
        }
    }

    fn new_line(&mut self) {
        if self.lines.last().is_none_or(|line| !line.trim().is_empty()) {
            self.lines.push(String::new());
        }
    }
}

/// The text of a page in HTML, one line per paragraph.
pub fn text(page: &str) -> String {
    let mut writer = Writer { lines: Vec::new() };
    let mut rest = page;
    while let Some(c) = rest.chars().next() {
        if c == '&' {
            let (c, length) = special(rest).unwrap_or(('&', 1));
            writer.add(c);
            rest = &rest[length..];
            continue;
        }
        if c != '<' {
            writer.add(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let is_tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c));
        if !is_tag {
            writer.add('<');
            rest = &rest[1..];
            continue;
        }
        let end = rest.find('>').unwrap_or(rest.len() - 1);
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let is_end = tag.starts_with('/');
        let name = tag.trim_start_matches('/');
        let end = name.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(name.len());
        let name = name[..end].to_ascii_lowercase();
        if BLOCKS.contains(&name.as_str()) {
            writer.new_line();
            if name == "li" && !is_end {
                "• ".chars().for_each(|c| writer.add(c));
            }
        } else if matches!(name.as_str(), "td" | "th") {
            writer.add(' ');
        } else if HIDDEN.contains(&name.as_str()) && !is_end && !tag.ends_with('/') {
            let close = alloc::format!("</{name}");
            rest = find(rest, &close).map_or("", |at| &rest[at..]);
        }
    }
    let lines = writer.lines.iter().map(|line| line.trim_end());
    lines.filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

/// The title of a page.
pub fn title(page: &str) -> Option<String> {
    let start = find(page, "<title")?;
    let start = start + page[start..].find('>')? + 1;
    let end = start + find(&page[start..], "</title")?;
    Some(text(&page[start..end])).filter(|title| !title.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_text_is_left() {
        let page = "<!doctype html><html><head><title>A &amp; B</title><style>p{}</style></head>\n\
            <body><!-- secret --><h1>Big\n  title</h1><p>One <b>two</b> &lt;three&gt; &#8364;&#x41;</p>\
            <ul><li>first<li>second</ul><SCRIPT>if (a < b) {}</SCRIPT>1 < 2 &unknown; ü<br><br>end";
        assert_eq!(
            text(page),
            "Big title\nOne two <three> €A\n• first\n• second\n1 < 2 &unknown; ü\nend"
        );
        assert_eq!(title(page).as_deref(), Some("A & B"));
        assert_eq!(title("nothing"), None);
        assert_eq!(text("\u{1b}[31mred"), "[31mred");
    }

    #[test]
    fn broken_pages_do_no_harm() {
        let page = "<p>ä &#xFFFFFFFF; <script>x</script> <!-- c --> <title>é</title> &amp;";
        for (at, _) in page.char_indices() {
            text(&page[..at]);
            text(&page[at..]);
            title(&page[at..]);
        }
        assert_eq!(text("<"), "<");
        assert_eq!(text("&"), "&");
        assert_eq!(text("<p"), "");
    }
}
