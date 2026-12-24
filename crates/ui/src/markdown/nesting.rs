/// Parsing and rendering markdown recurse once per nested block or mark, so a body
/// that nests far enough overflows the stack. A dev build overflows between 50 and 75
/// nested list items on the 8 MB main thread; other constructs get deeper.
const MAX_NESTING: usize = 50;

/// Whether `markdown` may nest deeper than the markdown view can render. The estimate
/// never parses, because parsing is what overflows, and errs on the high side.
pub(super) fn nests_too_deep(markdown: &str) -> bool {
    let mut list_columns = Vec::new();
    let mut tags = Vec::new();
    let mut emphasis = Emphasis::default();

    for line in markdown.lines() {
        let (quotes, content) = enter_containers(line, &mut list_columns);
        let mut open_tags = 0;
        if content.trim().is_empty() {
            // A blank line ends paragraphs and HTML blocks, except for these elements.
            if !tags
                .iter()
                .any(|tag: &String| matches!(tag.as_str(), "pre" | "script" | "style" | "textarea"))
            {
                tags.clear();
            }
            emphasis = Emphasis::default();
        } else {
            open_tags = track_tags(content, &mut tags);
            emphasis.track(content);
        }
        if quotes + list_columns.len() + open_tags + emphasis.depth() > MAX_NESTING {
            return true;
        }
    }
    false
}

/// Shows `markdown` as it was written, in a code block no line of it can close.
pub(super) fn as_plain_text(markdown: &str) -> String {
    let longest_run = markdown
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest_run.max(2) + 1);
    format!("{fence}text\n{markdown}\n{fence}")
}

/// Counts the quote markers that start `line` and updates the columns at which the
/// content of the open list items starts. Returns the rest of the line too.
fn enter_containers<'a>(line: &'a str, list_columns: &mut Vec<usize>) -> (usize, &'a str) {
    let mut quotes = 0;
    let mut column = 0;
    let mut rest = line;
    loop {
        let trimmed = rest.trim_start();
        column += rest[..rest.len() - trimmed.len()]
            .chars()
            .map(|space| if space == '\t' { 4 } else { 1 })
            .sum::<usize>();
        rest = trimmed;
        if let Some(quoted) = rest.strip_prefix('>') {
            quotes += 1;
            column += 1;
            rest = quoted;
            continue;
        }
        let Some(marker) = list_marker_len(rest).filter(|_| !is_thematic_break(rest)) else {
            return (quotes, rest);
        };
        list_columns.retain(|content_column| *content_column <= column);
        column += marker;
        list_columns.push(column + 1);
        rest = &rest[marker..];
    }
}

fn list_marker_len(text: &str) -> Option<usize> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let is_marker = match text.as_bytes().get(digits)? {
        b'-' | b'*' | b'+' => digits == 0,
        b'.' | b')' => digits > 0,
        _ => false,
    };
    let after_marker = &text[digits + usize::from(is_marker)..];
    (is_marker && (after_marker.is_empty() || after_marker.starts_with([' ', '\t'])))
        .then_some(digits + 1)
}

fn is_thematic_break(text: &str) -> bool {
    ['-', '*'].into_iter().any(|marker| {
        text.matches(marker).count() >= 3
            && text
                .chars()
                .all(|character| character == marker || character.is_whitespace())
    })
}

/// Opens and closes the HTML tags in `content` and returns the most open at once.
fn track_tags(content: &str, tags: &mut Vec<String>) -> usize {
    let mut deepest = tags.len();
    for tag in content.split('<').skip(1) {
        let (is_closing, tag) = tag
            .strip_prefix('/')
            .map_or((false, tag), |closing| (true, closing));
        if !tag.starts_with(|character: char| character.is_ascii_alphabetic()) {
            continue;
        }
        let name = tag
            .split(|character: char| character.is_whitespace() || matches!(character, '/' | '>'))
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if is_closing {
            if let Some(index) = tags.iter().rposition(|open| *open == name) {
                tags.truncate(index);
            }
        } else if !matches!(
            name.as_str(),
            "br" | "hr" | "img" | "input" | "source" | "wbr"
        ) {
            tags.push(name);
            deepest = deepest.max(tags.len());
        }
    }
    deepest
}

/// The emphasis markers of one paragraph.
#[derive(Default)]
struct Emphasis {
    open: usize,
    most_open: usize,
    closed: usize,
}

impl Emphasis {
    fn track(&mut self, content: &str) {
        let mut previous = None;
        let mut characters = content.chars().peekable();
        while let Some(marker) = characters.next() {
            if !matches!(marker, '*' | '_' | '~') {
                previous = Some(marker);
                continue;
            }
            let mut length = 1;
            while characters.next_if_eq(&marker).is_some() {
                length += 1;
            }
            let opens = characters.peek().is_some_and(|next| !next.is_whitespace())
                && !previous.is_some_and(char::is_alphanumeric);
            if opens {
                self.open += length;
                self.most_open = self.most_open.max(self.open);
            } else {
                self.open = self.open.saturating_sub(length);
                self.closed += length;
            }
            previous = Some(marker);
        }
    }

    /// Markers that nothing closes stay text, so pointers and globs do not count.
    fn depth(&self) -> usize {
        self.most_open.min(self.closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_bodies_that_nest_too_deep() {
        let nested_list = (0..200)
            .map(|depth| format!("{}- item\n", "  ".repeat(depth)))
            .collect::<String>();
        for body in [
            "> ".repeat(200),
            ">".repeat(200),
            format!("{}deep", "- ".repeat(200)),
            format!("{}deep", "1. ".repeat(200)),
            format!("{}deep", "> - ".repeat(100)),
            nested_list,
            format!("{}deep", "<blockquote>".repeat(200)),
            "<div>\n".repeat(200),
            format!("<pre>\n{}", "<b>\n\n".repeat(200)),
            format!("a {}deep{}", "<b>".repeat(200), "</b>".repeat(200)),
            format!("{}deep{}", "*a **b ".repeat(100), " c** d*".repeat(100)),
            format!("{}deep{}", "*".repeat(200), "*".repeat(200)),
        ] {
            assert!(nests_too_deep(&body), "{body}");
        }
    }

    #[test]
    fn keeps_ordinary_bodies() {
        for body in [
            "- item\n".repeat(200),
            "1. item\n   - nested\n".repeat(200),
            "> quoted\n".repeat(200),
            "- ".repeat(200),
            format!("{} title {}", "-".repeat(200), "=".repeat(200)),
            "<li>item</li>\n".repeat(200),
            "Returns `Vec<String>`.<br>\n\n".repeat(200),
            "a **bold** and *slanted* `snake_case_name`\n".repeat(200),
            "char *name;\n".repeat(200),
        ] {
            assert!(!nests_too_deep(&body), "{body}");
        }
    }

    #[test]
    fn plain_text_cannot_be_closed_by_its_content() {
        assert_eq!(as_plain_text("> a"), "```text\n> a\n```");
        assert_eq!(as_plain_text("````\nb"), "`````text\n````\nb\n`````");
    }
}
