// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads the project's Markdown, whose prose is wrapped at 72 columns.

/// `text` with each wrapped paragraph and list item joined into one line, so a
/// check that reads line by line sees all of it. Headings, tables, code blocks
/// and front matter keep their lines.
pub(crate) fn unwrapped(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fenced = false;
    let mut open = false;
    for line in text.lines() {
        let content = line.trim_start();
        let fence = content.starts_with("```") || content.starts_with("~~~");
        if fence {
            fenced = !fenced;
        }
        let whole_line = fence
            || fenced
            || content.is_empty()
            || content == "---"
            || content.starts_with(['#', '|', '>']);
        match out.last_mut() {
            Some(last) if open && !whole_line && !starts_list_item(content) => {
                last.push(' ');
                last.push_str(content);
            }
            _ => out.push(line.to_string()),
        }
        open = !whole_line;
    }
    out.join("\n")
}

/// Whether `content` opens a list item: `- `, `* `, `+ ` or `1. `.
fn starts_list_item(content: &str) -> bool {
    let after_number = content.trim_start_matches(|c: char| c.is_ascii_digit());
    content.starts_with("- ")
        || content.starts_with("* ")
        || content.starts_with("+ ")
        || (after_number.len() < content.len() && after_number.starts_with(". "))
}

#[test]
fn unwrapped_joins_prose_and_keeps_every_other_line() {
    let text = "\
# Heading
A paragraph
of two lines.

- `J33005` ObsoleteSourceLevel, javac ref:
  `compiler.warn.option.obsolete.source`.
- Another item
  1. nested
     item

| a |
| - |

```text
two
lines
```
";
    let expected = "\
# Heading
A paragraph of two lines.

- `J33005` ObsoleteSourceLevel, javac ref: `compiler.warn.option.obsolete.source`.
- Another item
  1. nested item

| a |
| - |

```text
two
lines
```";
    assert_eq!(unwrapped(text), expected);
}
