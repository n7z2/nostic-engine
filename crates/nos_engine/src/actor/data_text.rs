//! A data asset's file changed a field at a time: only the text of that field
//! changes, so comments, layout, what the game no longer knows and a value
//! [`DataAsset`] can't hold (a word alone, `Red`) stay as they're written. For
//! tools that edit the files; a game only reads them.

use std::{collections::BTreeMap, ops::Range, path::Path};

use ron::Value;

use super::DataAsset;

/// A data asset's file as its text, with what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct DataText {
    text: String,
    asset: DataAsset,
}

impl DataText {
    /// A new one of the kind `kind`, all at its defaults.
    pub fn new(kind: &str) -> Self {
        let kind = kind.to_owned();
        let text = format!("(\n    kind: {},\n    fields: {{}},\n)\n", ron::to_string(&kind).unwrap_or_default());
        Self { text, asset: DataAsset::new(kind) }
    }

    /// From a file's text; why not, if it isn't a data asset's
    /// ([`DataAsset::from_text`]).
    pub fn from_text(text: impl Into<String>) -> Result<Self, String> {
        let text = text.into();
        let asset = DataAsset::from_text(&text)?;
        Ok(Self { text, asset })
    }

    /// Writes it to `path`, whole or not at all.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        crate::level::write_safely(path, &self.text)
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The kind of data it says it is.
    pub fn kind(&self) -> &str {
        &self.asset.kind
    }

    /// The fields it says something of: those that differ from the kind's
    /// defaults, and any the game doesn't know.
    pub fn fields(&self) -> &BTreeMap<String, Value> {
        &self.asset.fields
    }

    /// What's written for the field `name`, as it's written; none if nothing is.
    pub fn written(&self, name: &str) -> Option<&str> {
        let entry = entries(&self.text)?.into_iter().rev().find(|entry| entry.name == name)?;
        self.text.get(entry.value)
    }

    /// Gives the field `name` a value, or with none takes it out, so it has the
    /// kind's default. Of a list only the items that change are written anew. All
    /// else stays as it's written; if that can't be done, nothing changes.
    pub fn set(&mut self, name: &str, value: Option<&Value>) -> Result<(), String> {
        if self.asset.fields.get(name) == value {
            return Ok(());
        }
        let mut wanted = self.asset.clone();
        match value {
            Some(value) => drop(wanted.fields.insert(name.to_owned(), value.clone())),
            None => drop(wanted.fields.remove(name)),
        }
        let mut text = self.text.clone();
        let cannot = || format!("\"{name}\" can't be changed in its file as that is written");
        match value {
            Some(value) => write_field(&mut text, name, self.asset.fields.get(name), value),
            None => remove_field(&mut text, name),
        }
        .ok_or_else(cannot)?;
        // Whatever the file looks like, it says what it said and the new value.
        let changed = Self::from_text(text).ok().filter(|new| new.asset == wanted).ok_or_else(cannot)?;
        *self = changed;
        Ok(())
    }
}

/// A field's line in a file: its name, and where its value is.
struct Entry {
    name: String,
    value: Range<usize>,
}

/// What's between two brackets, apart by commas.
struct Items {
    each: Vec<Range<usize>>,
    /// Where the closing bracket is.
    end: usize,
}

fn byte(text: &str, at: usize) -> Option<u8> {
    text.as_bytes().get(at).copied()
}

/// After the comment starting at `at`, before the line's end; none if there's none.
fn after_comment(text: &str, at: usize) -> Option<usize> {
    let rest = text.get(at..)?;
    if rest.starts_with("//") {
        let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
        let windows = line.len() < rest.len() && line.ends_with('\r');
        return Some(at + line.len() - windows as usize);
    }
    if !rest.starts_with("/*") {
        return None;
    }
    let (mut depth, mut to) = (1, at + 2);
    while depth > 0 {
        let rest = text.get(to..)?;
        let close = rest.find("*/")?;
        // One inside another, as ron reads them.
        match rest.find("/*").filter(|open| *open < close) {
            Some(open) => (depth, to) = (depth + 1, to + open + 2),
            None => (depth, to) = (depth - 1, to + close + 2),
        }
    }
    Some(to)
}

/// After the spaces, line ends and comments at `at`.
fn after_blank(text: &str, mut at: usize) -> usize {
    while at < text.len() {
        match text[at..].chars().next() {
            Some(c) if c.is_whitespace() => at += c.len_utf8(),
            _ => match after_comment(text, at) {
                Some(after) => at = after,
                None => break,
            },
        }
    }
    at
}

/// After the text in quotes, the character or the word at `at`, else after that
/// one sign.
fn after_token(text: &str, at: usize) -> Option<usize> {
    let rest = text.get(at..)?;
    let first = rest.chars().next()?;
    match first {
        '"' => {
            let mut to = at + 1;
            loop {
                match byte(text, to)? {
                    b'"' => return Some(to + 1),
                    b'\\' => to += 2,
                    _ => to += 1,
                }
            }
        }
        // '"' and ',' are characters, not a text or the end of an item.
        '\'' => {
            let inside = rest[1..].chars().next()?;
            let from = at + 1 + inside.len_utf8() + if inside == '\\' { 1 } else { 0 };
            Some(from + text.get(from..)?.find('\'')? + 1)
        }
        c if c.is_alphanumeric() || c == '_' => {
            let hashes = rest[1..].len() - rest[1..].trim_start_matches('#').len();
            if c == 'r' && rest[1 + hashes..].starts_with('"') {
                let from = at + 1 + hashes + 1;
                let end = format!("\"{}", "#".repeat(hashes));
                return Some(from + text.get(from..)?.find(&end)? + end.len());
            }
            let word = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
            Some(at + word)
        }
        c => Some(at + c.len_utf8()),
    }
}

/// What's in the brackets that open at `open`; none if they don't close.
fn items(text: &str, open: usize) -> Option<Items> {
    let mut each = Vec::new();
    let mut at = after_blank(text, open + 1);
    loop {
        match byte(text, at)? {
            b')' | b']' | b'}' => return Some(Items { each, end: at }),
            b',' => at = after_blank(text, at + 1),
            _ => {
                let (start, mut end, mut depth) = (at, at, 0);
                loop {
                    match byte(text, at)? {
                        b',' | b')' | b']' | b'}' if depth == 0 => break,
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' => depth -= 1,
                        _ => {}
                    }
                    end = after_token(text, at)?;
                    at = after_blank(text, end);
                }
                each.push(start..end);
            }
        }
    }
}

/// Where the value of `name: value` starts, `start` being where the name does.
fn value_of(text: &str, start: usize) -> Option<usize> {
    let colon = after_blank(text, after_token(text, start)?);
    (byte(text, colon)? == b':').then(|| after_blank(text, colon + 1))
}

/// Where the bracket around the whole file is.
fn file_bracket(text: &str) -> Option<usize> {
    let mut at = after_blank(text, 0);
    while text.get(at..)?.starts_with("#!") {
        at = after_blank(text, at + text[at..].find(']')? + 1);
    }
    if byte(text, at)? != b'(' {
        at = after_blank(text, after_token(text, at)?); // the struct's name
    }
    (byte(text, at)? == b'(').then_some(at)
}

/// Where the bracket around its fields is; none if it has no `fields`.
fn fields_bracket(text: &str) -> Option<usize> {
    let all = items(text, file_bracket(text)?)?;
    let is_fields = |item: &&Range<usize>| after_token(text, item.start).is_some_and(|end| &text[item.start..end] == "fields");
    let open = value_of(text, all.each.iter().find(is_fields)?.start)?;
    (byte(text, open)? == b'{').then_some(open)
}

/// The fields written in a file, in its order.
fn entries(text: &str) -> Option<Vec<Entry>> {
    let Some(open) = fields_bracket(text) else { return Some(Vec::new()) };
    let entry = |item: Range<usize>| {
        let name = ron::from_str(text.get(item.start..after_token(text, item.start)?)?).ok()?;
        Some(Entry { name, value: value_of(text, item.start)?..item.end })
    };
    items(text, open)?.each.into_iter().map(entry).collect()
}

/// How `text`'s lines end.
fn line_end(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// The spaces the line of `at` starts with.
fn indent_at(text: &str, at: usize) -> &str {
    let line = &text[text[..at].rfind('\n').map_or(0, |end| end + 1)..at];
    &line[..line.len() - line.trim_start().len()]
}

/// `value` as a file has it, its further lines `indent` in.
fn value_text(value: &Value, indent: &str, line_end: &str) -> Option<String> {
    let config = ron::ser::PrettyConfig::default().new_line("\n".into());
    let text = ron::ser::to_string_pretty(value, config).ok()?;
    Some(text.replace('\n', &format!("{line_end}{indent}")))
}

/// The end of the line of `at`, if nothing but a comment comes before it.
fn blank_to_line_end(text: &str, mut at: usize) -> Option<usize> {
    loop {
        match text.get(at..)?.chars().next()? {
            '\n' => return Some(at),
            '\r' if byte(text, at + 1) == Some(b'\n') => return Some(at),
            c if c.is_whitespace() => at += c.len_utf8(),
            _ => at = after_comment(text, at)?,
        }
    }
}

/// Puts an item in the brackets at `open`, after the `after`th (none: first), on
/// a line of its own where the brackets have lines. `new` writes it, given how far
/// in it goes.
fn insert(text: &mut String, open: usize, after: Option<usize>, new: impl FnOnce(&str) -> Option<String>) -> Option<()> {
    let all = items(text, open)?;
    let nl = line_end(text);
    let outer = indent_at(text, open).to_owned();
    // Empty ones open up where the file has lines at all.
    let lines = text[open..all.end].contains('\n') || all.each.is_empty() && text[..open].contains('\n');
    let first = all.each.first().map(|item| item.start);
    let own_line = first.map(|at| (indent_at(text, at), &text[text[..at].rfind('\n').map_or(0, |end| end + 1)..at]));
    let indent = match own_line {
        _ if !lines => outer.clone(),
        Some((indent, before)) if indent == before => indent.to_owned(),
        _ => format!("{outer}    "),
    };
    let new = new(&indent)?;
    let Some(after) = after else {
        let at = open + 1;
        let (at, new) = match (lines, blank_to_line_end(text, at)) {
            (false, _) if all.each.is_empty() => (at, new),
            (false, _) => (at, format!("{new}, ")),
            (true, Some(end)) => (end, format!("{nl}{indent}{new},")),
            (true, None) if all.each.is_empty() => (at, format!("{nl}{indent}{new},{nl}{outer}")),
            (true, None) => (at, format!("{nl}{indent}{new},")),
        };
        text.insert_str(at, &new);
        return Some(());
    };
    let item = all.each.get(after)?;
    let is_last = after + 1 == all.each.len();
    let comma = after_blank(text, item.end);
    let at = if byte(text, comma)? == b',' {
        comma + 1
    } else {
        text.insert(item.end, ',');
        item.end + 1
    };
    let (at, new) = match lines {
        true => (blank_to_line_end(text, at).unwrap_or(at), format!("{nl}{indent}{new},")),
        false => (at, if is_last { format!(" {new}") } else { format!(" {new},") }),
    };
    text.insert_str(at, &new);
    Some(())
}

/// Takes the `index`th item out of the brackets at `open`, with its comma and its
/// line; a comment beside it stays.
fn remove(text: &mut String, open: usize, index: usize) -> Option<()> {
    let all = items(text, open)?;
    let item = all.each.get(index)?.clone();
    let comma = after_blank(text, item.end);
    if byte(text, comma)? == b',' {
        text.remove(comma);
    }
    let at = item.start;
    text.replace_range(item, "");
    let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let end = text[at..].find('\n').map(|end| at + end + 1);
    if let Some(end) = end.filter(|end| start > open && text[start..*end].trim().is_empty()) {
        text.replace_range(start..end, "");
    } else if text[at..].starts_with([')', ']', '}']) {
        // The last in its line: the comma before it goes too.
        let before = index.checked_sub(1).map(|before| all.each[before].end);
        if let Some(before) = before.filter(|before| text[*before..at].trim() == ",") {
            text.replace_range(before..at, "");
        }
    } else if text[at..].starts_with(' ') && text[..at].ends_with([' ', '(', '[', '{']) {
        text.remove(at);
    }
    Some(())
}

fn remove_field(text: &mut String, name: &str) -> Option<()> {
    // One written twice too, else the first would count then.
    while let Some(index) = entries(text)?.iter().rposition(|entry| entry.name == name) {
        remove(text, fields_bracket(text)?, index)?;
    }
    Some(())
}

/// Writes `value` for the field `name`, which was `old`.
fn write_field(text: &mut String, name: &str, old: Option<&Value>, value: &Value) -> Option<()> {
    if fields_bracket(text).is_none() {
        let open = file_bracket(text)?;
        let last = items(text, open)?.each.len().checked_sub(1);
        insert(text, open, last, |_| Some("fields: {}".into()))?;
    }
    let all = entries(text)?;
    if let Some(entry) = all.iter().rev().find(|entry| entry.name == name) {
        let at = entry.value.start;
        return match (old, value) {
            (Some(Value::Seq(old)), Value::Seq(new)) if !old.is_empty() && !new.is_empty() && byte(text, at)? == b'[' => {
                write_list(text, at, old, new)
            }
            _ => {
                let new = value_text(value, indent_at(text, at), line_end(text))?;
                text.replace_range(entry.value.clone(), &new);
                Some(())
            }
        };
    }
    // Among the others by its name, as they're written when nobody moved them;
    // after one rather than before the next, whose comment may be above it.
    let after = all.iter().rposition(|entry| entry.name.as_str() < name);
    let nl = line_end(text);
    insert(text, fields_bracket(text)?, after, |indent| {
        Some(format!("{}: {}", ron::to_string(name).ok()?, value_text(value, indent, nl)?))
    })
}

/// Makes the list at `open`, whose items are `old`, say `new`: what's the same at
/// its start and its end stays as it's written.
fn write_list(text: &mut String, open: usize, old: &[Value], new: &[Value]) -> Option<()> {
    let nl = line_end(text);
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let most = old.len().min(new.len()) - start;
    let end = old.iter().rev().zip(new.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
    let (gone, come) = (old.len() - start - end, new.len() - start - end);
    let both = gone.min(come);
    for index in (start + both..start + gone).rev() {
        remove(text, open, index)?;
    }
    for index in start..start + both {
        let item = items(text, open)?.each.get(index)?.clone();
        let written = value_text(&new[index], indent_at(text, item.start), nl)?;
        text.replace_range(item, &written);
    }
    for index in start + both..start + come {
        insert(text, open, index.checked_sub(1), |indent| value_text(&new[index], indent, nl))?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Value {
        ron::from_str(text).unwrap()
    }

    /// `text` after its field `name` is set, or taken out.
    fn set(text: &str, name: &str, to: Option<&str>) -> String {
        let mut data = DataText::from_text(text).unwrap();
        data.set(name, to.map(value).as_ref()).unwrap();
        data.text().to_owned()
    }

    const TAPE: &str = r##"#![enable(implicit_some)]
// The tape in the living room.
(
    kind: "Item", /* not a Key */
    fields: {
        // What the player reads, "name" in the menu.
        "name": "Video Tape", // as on its label
        "paint": Red,
        'x': 1,
        "note": r#"a "quoted" { text"#,
        "lines": [
            "one", // the first
            "two, and a }",
        ],
    },
)
"##;

    /// [`TAPE`] without what no data asset can have: a name that isn't text.
    fn tape() -> String {
        TAPE.replace("        'x': 1,\n", "")
    }

    #[test]
    fn only_the_text_of_the_changed_field_changes() {
        let tape = tape();
        assert_eq!(set(&tape, "name", Some(r#""Old \"Tape\"""#)), tape.replace(r#""Video Tape""#, r#""Old \"Tape\"""#));
        // A word alone stays, also as another field is taken out.
        let without = set(&tape, "name", None);
        assert_eq!(without, tape.replace(r#""name": "Video Tape", // as"#, "// as"), "its comments stay");
        assert!(without.contains("\"paint\": Red,"));
        assert_eq!(set(&tape, "note", None), tape.replace("        \"note\": r#\"a \"quoted\" { text\"#,\n", ""));
        // And can be written over.
        assert_eq!(set(&tape, "paint", Some("\"Blue\"")), tape.replace("Red", "\"Blue\""));
        // A new one goes by its name, on its own line, above the next one's comment.
        let heavy = set(&tape, "mass", Some("2.5"));
        assert!(heavy.contains("        \"mass\": 2.5,\n"), "{heavy}");
        assert_eq!(heavy.replace("        \"mass\": 2.5,\n", ""), tape);
        assert_eq!(set(&tape, "zone", Some("1")), tape.replace("        ],\n", "        ],\n        \"zone\": 1,\n"));
    }

    #[test]
    fn only_the_changed_items_of_a_list_are_written_anew() {
        let tape = tape();
        let lines = |new: &str| set(&tape, "lines", Some(new));
        assert_eq!(lines(r#"["one", "2"]"#), tape.replace(r#""two, and a }""#, r#""2""#));
        assert_eq!(lines(r#"["one", "half", "two, and a }"]"#), tape.replace("// the first\n", "// the first\n            \"half\",\n"));
        assert_eq!(lines(r#"["two, and a }"]"#), tape.replace("\"one\", // the", "// the"));
        assert_eq!(lines(r#"["one", "two, and a }", "three"]"#), tape.replace("a }\",\n", "a }\",\n            \"three\",\n"));
        assert_eq!(lines("[]"), tape.replace("[\n            \"one\", // the first\n            \"two, and a }\",\n        ]", "[]"));
        let one_line = r#"(kind: "Item", fields: {"lines": ["a", "b", "c"]})"#;
        assert_eq!(set(one_line, "lines", Some(r#"["a", "c"]"#)), r#"(kind: "Item", fields: {"lines": ["a", "c"]})"#);
        assert_eq!(set(one_line, "lines", Some(r#"["a", "b"]"#)), r#"(kind: "Item", fields: {"lines": ["a", "b"]})"#);
        assert_eq!(set(one_line, "lines", Some(r#"["z", "a", "b", "c", "d"]"#)), r#"(kind: "Item", fields: {"lines": ["z", "a", "b", "c", "d"]})"#);
    }

    #[test]
    fn a_file_of_one_line_or_without_fields_is_written_in() {
        assert_eq!(set(r#"(kind: "Item")"#, "name", Some("\"Tape\"")), r#"(kind: "Item", fields: {"name": "Tape"})"#);
        assert_eq!(set(r#"(kind:"Item",fields:{"b":1})"#, "a", Some("true")), r#"(kind:"Item",fields:{"a": true, "b":1})"#);
        assert_eq!(set(r#"(kind: "Item", fields: {"a": 1, "c": 3})"#, "b", Some("2")), r#"(kind: "Item", fields: {"a": 1, "b": 2, "c": 3})"#);
        assert_eq!(set(r#"(kind: "Item", fields: {"a": 1, "c": 3})"#, "c", None), r#"(kind: "Item", fields: {"a": 1})"#);
        assert_eq!(set(r#"(kind: "Item", fields: {"a": 1, "c": 3})"#, "a", None), r#"(kind: "Item", fields: {"c": 3})"#);
        // Written twice, the last counts: it's the one changed, and both go.
        let twice = r#"(kind: "Item", fields: {"a": 1, "a": 2})"#;
        assert_eq!(set(twice, "a", Some("5")), r#"(kind: "Item", fields: {"a": 1, "a": 5})"#);
        assert_eq!(set(twice, "a", None), r#"(kind: "Item", fields: {})"#);
        // Without a comma after the last one.
        let lines = "(\n  kind: \"Item\",\n  fields: {\n    \"a\": 1 // one\n  }\n)";
        assert_eq!(set(lines, "b", Some("2")), "(\n  kind: \"Item\",\n  fields: {\n    \"a\": 1, // one\n    \"b\": 2,\n  }\n)");
    }

    #[test]
    fn a_new_one_fills_up_and_empties_again_with_windows_line_ends_too() {
        let mut data = DataText::new("Item");
        assert_eq!(DataText::from_text(data.text()).unwrap(), data);
        data.set("names", Some(&value(r#"["a", "é\nb"]"#))).unwrap();
        data.set("mass", Some(&value("2.0"))).unwrap();
        let filled = "(\n    kind: \"Item\",\n    fields: {\n        \"mass\": 2.0,\n        \"names\": [\n            \"a\",\n            \"é\\nb\",\n        ],\n    },\n)\n";
        assert_eq!(data.text(), filled);
        // As `DataAsset::save` writes it.
        let saved = ron::ser::to_string_pretty(&data.asset, ron::ser::PrettyConfig::default().new_line("\n".into())).unwrap();
        assert_eq!(filled.trim_end(), saved);

        let mut windows = DataText::from_text(filled.replace('\n', "\r\n")).unwrap();
        windows.set("name", Some(&value("\"x\""))).unwrap();
        windows.set("names", Some(&value(r#"["a", "c", "d"]"#))).unwrap();
        assert_eq!(windows.text().matches('\n').count(), windows.text().matches("\r\n").count());
        assert!(windows.text().contains("\r\n        \"name\": \"x\",\r\n"), "{}", windows.text());
        for name in ["name", "names", "mass"] {
            windows.set(name, None).unwrap();
        }
        assert!(windows.fields().is_empty());
        assert_eq!(windows.written("name"), None);
        assert_eq!(DataText::from_text(tape()).unwrap().written("paint"), Some("Red"));
    }

    /// What goes after a comment on a line goes after its whole line end.
    #[test]
    fn a_comment_ends_before_its_line_does() {
        let file = "(\r\n  kind: \"Item\", fields: { // all\r\n    \"b\": 1, // one\r\n    \"l\": [ // two\r\n      1, // three\r\n    ],\r\n  })";
        assert_eq!(set(file, "c", Some("2")), file.replace("// one\r\n", "// one\r\n    \"c\": 2,\r\n"));
        assert_eq!(set(file, "a", Some("2")), file.replace("// all\r\n", "// all\r\n    \"a\": 2,\r\n"));
        assert_eq!(set(file, "l", Some("[1, 2]")), file.replace("// three\r\n", "// three\r\n      2,\r\n"));
        assert_eq!(set(file, "l", Some("[0, 5, 1]")), file.replace("// two\r\n", "// two\r\n      0,\r\n      5,\r\n"));
    }

    /// A file some editor put a byte order mark in is refused, as the game does, so
    /// nothing is ever written to it.
    #[test]
    fn a_file_with_a_byte_order_mark_is_refused() {
        let marked = format!("\u{feff}{}", DataText::new("Item").text());
        assert!(DataText::from_text(marked.clone()).is_err() && DataAsset::from_text(&marked).is_err());
    }

    /// Whatever is set in whatever file, the rest says what it said.
    #[test]
    fn nothing_else_is_lost_in_any_layout() {
        let files = [
            tape(),
            "(kind:\"Item\",fields:{})".into(),
            "DataAsset(\n\tfields: { // all\n\t\t/* a, b */ \"b\": [1, /* , */ 2], \"c\": (x: 1, y: [2]),\n\t\t\"q\": '\"', \"s\": '\\'',\n\t},\n\tkind: \"Item\")".into(),
            "(kind: \"Item\", fields: {\n\"b\": Some(\"x\"), // one, two\n\n\n  \"c\": {\"a\": 1} })".into(),
        ];
        // As Windows ends lines too.
        let windows: Vec<String> = files.iter().map(|file: &String| file.replace('\n', "\r\n")).collect();
        for file in files.into_iter().chain(windows) {
            for name in ["a", "b", "c", "lines", "zz"] {
                for to in [None, Some("1"), Some("[1]"), Some("[1, 2, 3]"), Some("[0, 2]"), Some("\"// }\"")] {
                    let mut data = DataText::from_text(file.as_str()).unwrap();
                    let mut wanted = data.fields().clone();
                    match to {
                        Some(to) => drop(wanted.insert(name.into(), value(to))),
                        None => drop(wanted.remove(name)),
                    }
                    data.set(name, to.map(value).as_ref()).unwrap_or_else(|why| panic!("{why}: {name} {to:?} in {file}"));
                    assert_eq!(*data.fields(), wanted);
                    let comments = |text: &str| text.matches("//").count() + text.matches("/*").count();
                    // (One inside the value that's replaced goes with it.)
                    let least = comments(&file).saturating_sub((name == "b" || name == "lines") as usize);
                    assert!(comments(data.text()) >= least, "{name} {to:?}: {}", data.text());
                    let ends = |end: &str| data.text().matches(end).count();
                    let wanted = if file.contains('\r') { ends("\n") } else { 0 };
                    assert_eq!((ends("\r\n"), ends("\r")), (wanted, wanted), "{name} {to:?}: {:?}", data.text());
                }
            }
        }
    }
}
