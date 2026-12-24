use std::thread;

use markdown::{ParseOptions, mdast::Node};

/// Parsing and rendering markdown recurse once per nested block or mark, so a body that nests
/// far enough overflows the stack. Longer bodies parse on background threads, which have only
/// 512 KB of it: an optimized build overflows there somewhat above 100 levels.
const MAX_NESTING: usize = 50;

/// Room to parse whatever fits in the 64 KB GitHub accepts. Only the part in use takes memory.
const MEASURING_STACK_BYTES: usize = 1 << 30;

/// Whether `markdown` nests deeper than the markdown view can parse and render.
pub(super) fn nests_too_deep(markdown: &str) -> bool {
    // Parsing thousands of nested quotes or lists takes seconds, so they are found without it.
    let containers = container_depth(markdown);
    if containers > MAX_NESTING {
        return true;
    }
    // Every other level takes at least one of these, so most bodies are not parsed here.
    let marks = markdown
        .bytes()
        .filter(|byte| matches!(byte, b'*' | b'_' | b'~' | b'[' | b'<'))
        .count();
    if containers + marks <= MAX_NESTING {
        return false;
    }

    thread::scope(|scope| {
        let measured = thread::Builder::new()
            .stack_size(MEASURING_STACK_BYTES)
            .spawn_scoped(scope, || {
                markdown::to_mdast(markdown, &ParseOptions::gfm())
                    .is_ok_and(|root| nesting(&root, &mut Vec::new()) > MAX_NESTING)
            });
        match measured {
            Ok(measured) => measured.join().unwrap_or(true),
            Err(error) => {
                tracing::warn!(%error, "showing markdown as text because its nesting is unknown");
                true
            }
        }
    })
}

/// How many quotes and list items the lines of `markdown` nest at most.
fn container_depth(markdown: &str) -> usize {
    let mut list_columns = Vec::new();
    markdown
        .lines()
        // A carriage return alone ends a line in markdown too.
        .flat_map(|line| line.split('\r'))
        .map(|line| enter_containers(line, &mut list_columns) + list_columns.len())
        .max()
        .unwrap_or_default()
}

/// The most levels open at once in `node`, counting the HTML `tags` its siblings left open.
fn nesting(node: &Node, tags: &mut Vec<String>) -> usize {
    if let Node::Html(html) = node {
        return track_tags(&html.value, tags);
    }
    let Some(children) = node.children() else {
        return tags.len();
    };
    match node {
        Node::Emphasis(_)
        | Node::Strong(_)
        | Node::Delete(_)
        | Node::Link(_)
        | Node::LinkReference(_) => {
            1 + children
                .iter()
                .map(|child| nesting(child, tags))
                .max()
                .unwrap_or_default()
        }
        // Tags pair up within one block only.
        _ => {
            let mut tags = Vec::new();
            let inner = children
                .iter()
                .map(|child| nesting(child, &mut tags))
                .max()
                .unwrap_or_default();
            let is_container = matches!(
                node,
                Node::Blockquote(_) | Node::ListItem(_) | Node::FootnoteDefinition(_)
            );
            inner + usize::from(is_container)
        }
    }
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
/// content of the open list items starts.
fn enter_containers(line: &str, list_columns: &mut Vec<usize>) -> usize {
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
            return quotes;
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
            format!("{}deep{}", " *(".repeat(200), ")*".repeat(200)),
            format!("{}deep{}", " ~~(".repeat(200), ")~~".repeat(200)),
            format!("|a|\n|-|\n|{}deep{}|", " _(".repeat(200), ")_".repeat(200)),
            format!("{}deep{}", "*a [b*](c) ".repeat(200), " d*".repeat(200)),
            format!("{}deep{}", "*a `b*` ".repeat(200), " d*".repeat(200)),
            format!("a\r\r{}", "> ".repeat(200)),
            format!("<?x>\n{}", "<blockquote>a\n\n".repeat(200)),
            format!("<![CDATA[>\n{}", "<blockquote>a\n\n".repeat(200)),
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
            "**`name`**: text\n".repeat(200),
            format!("|a|b|\n|-|-|\n{}", "|**x**|<b>y</b>|\n".repeat(200)),
            format!(
                "```\n{}```",
                "at <rustc_middle::Ty as Trait>::call\n".repeat(200)
            ),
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
