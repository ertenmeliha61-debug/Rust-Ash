//! Changes of texts.

use std::ops::Range;

/// The replacement of a part of a text.
#[derive(Clone, Debug)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}
impl Edit {
    pub fn insert(at: usize, text: &str) -> Edit {
        Edit { range: at..at, text: text.to_owned() }
    }
}
/// Applies edits that do not overlap. What is inserted in front of a replaced part stays.
pub fn apply(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let mut out = text.to_owned();
    for edit in edits.iter().rev() {
        out.replace_range(edit.range.clone(), &edit.text);
    }
    out
}

pub fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |newline| newline + 1)
}
pub fn rest_of_line(text: &str, at: usize) -> &str {
    text[at..].split('\n').next().unwrap_or_default()
}
/// The whitespace at the start of the line.
pub fn indentation(text: &str, at: usize) -> String {
    let line = &text[line_start(text, at)..];
    line.chars().take_while(|c| matches!(c, ' ' | '\t')).collect()
}
/// Indents every line that is not empty.
pub fn indented(text: &str, indent: &str) -> String {
    let lines = text.trim_end().split('\n').map(|line| match line {
        "" => String::new(),
        line => format!("{indent}{line}"),
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The changed lines with some lines around them, like a unified diff.
pub fn diff(before: &str, after: &str) -> String {
    const CONTEXT: usize = 3;
    let (before, after): (Vec<&str>, Vec<&str>) =
        (before.lines().collect(), after.lines().collect());
    let lines = diff_lines(&before, &after);
    let mut out = String::new();
    let mut last_shown = None;
    for (index, (sign, line)) in lines.iter().enumerate() {
        let nearby = &lines[index.saturating_sub(CONTEXT)..(index + CONTEXT + 1).min(lines.len())];
        if nearby.iter().all(|(sign, _)| *sign == ' ') {
            continue;
        }
        if last_shown.is_some_and(|last| last + 1 != index) {
            out += "...\n";
        }
        last_shown = Some(index);
        out += format!("{sign} {line}").trim_end();
        out.push('\n');
    }
    out
}
/// All lines, with a sign that says whether they were removed, added, or kept.
fn diff_lines<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(char, &'a str)> {
    let same_start = before.iter().zip(after).take_while(|(a, b)| a == b).count();
    let (start, before) = before.split_at(same_start);
    let after = &after[same_start..];
    let same_end = before.iter().rev().zip(after.iter().rev()).take_while(|(a, b)| a == b).count();
    let (before, end) = before.split_at(before.len() - same_end);
    let after = &after[..after.len() - same_end];

    // The length of the longest common subsequence of what is left, from each position on
    let mut common = vec![vec![0usize; after.len() + 1]; before.len() + 1];
    for i in (0..before.len()).rev() {
        for j in (0..after.len()).rev() {
            common[i][j] = if before[i] == after[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let mut lines: Vec<(char, &str)> = start.iter().map(|line| (' ', *line)).collect();
    let (mut i, mut j) = (0, 0);
    while i < before.len() || j < after.len() {
        if i < before.len() && j < after.len() && before[i] == after[j] {
            lines.push((' ', before[i]));
            (i, j) = (i + 1, j + 1);
        } else if j == after.len() || (i < before.len() && common[i + 1][j] >= common[i][j + 1]) {
            lines.push(('-', before[i]));
            i += 1;
        } else {
            lines.push(('+', after[j]));
            j += 1;
        }
    }
    lines.extend(end.iter().map(|line| (' ', *line)));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_are_applied_from_the_end() {
        let edits = vec![Edit::insert(0, "x"), Edit { range: 1..2, text: "yy".into() }];
        assert_eq!(apply("abc", edits), "xayyc");
    }
    #[test]
    fn diffs_show_what_changed() {
        assert_eq!(diff("a\nb\nc\n", "a\nx\nc\nd\n"), "  a\n- b\n+ x\n  c\n+ d\n");
        let before: String = (0..20).map(|line| format!("{line}\n")).collect();
        let after = before.replace("\n4\n", "\n").replace("\n15\n", "\n15\nnew\n");
        let expected =
            "  1\n  2\n  3\n- 4\n  5\n  6\n  7\n...\n  13\n  14\n  15\n+ new\n  16\n  17\n  18\n";
        assert_eq!(diff(&before, &after), expected);
        assert_eq!(diff("", "a\n"), "+ a\n");
        assert_eq!(diff("a\n", "a\n"), "");
    }
    #[test]
    fn indentation_of_lines() {
        assert_eq!(indented("a\n\n  b\n", "  "), "  a\n\n    b");
        assert_eq!(indentation("a\n    bc", 7), "    ");
    }
}
