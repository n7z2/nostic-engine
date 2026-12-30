//! What a file of `assets/` names: the texts in quotes of a `.ron` file (a level, a
//! prefab, a material, a data asset, import settings...) or of a shader's `#import`s. The
//! editor's Assets reads them to find what uses an asset (Unreal's referencers) and
//! Export Game to take only what's used (Unreal's cook following a package's imports).
//! What a glTF model names: [`crate::import::files_a_model_names`].

use std::{borrow::Cow, ops::Range};

/// A text in quotes of a `.ron` file.
pub struct Quoted<'a> {
    /// What's between the quotes, as it's written there.
    pub inside: Range<usize>,
    /// What that says: `Kid's Bed` for `Kid\'s Bed`.
    pub says: Cow<'a, str>,
    /// Written as `r"..."`: nothing in it is read otherwise than it's written.
    pub raw: bool,
    /// It's the name of what comes after it (`"picture": ...`).
    pub is_name: bool,
    /// What each bracket it's in says before its `:` there, outermost first (""
    /// for nothing), with a number of its own for each bracket.
    pub place: Vec<(usize, Cow<'a, str>)>,
}

/// The fields of a level or prefab whose texts in quotes are never an asset's path,
/// also in a list or a `Some(...)`: names of objects, folders of the Scene, classes,
/// tags, events. All else a level object's `asset_paths_mut` gives; a test of the
/// editor's compares the two for every text a level can have.
pub const NOT_PATHS: [&str; 22] = [
    "autoplay", "camera", "class", "event", "filter", "folder", "folders", "group", "hud_class", "kind", "mesh", "name",
    "object", "only_tag", "player_class", "point", "responses", "rules_class", "tags", "to", "values", "vectors",
];

/// Whether `one`, a text in quotes of a `.ron` file, may be an asset's path by where
/// it is: not the name of what follows it (`"picture":`), nor in a field of
/// [`NOT_PATHS`]; any text of a class's or data asset's `fields` may be (the game's
/// classes decide what those are).
pub fn may_be_path(one: &Quoted) -> bool {
    if one.is_name {
        return false;
    }
    if one.place.iter().any(|(_, name)| name == "fields") {
        return true;
    }
    let field = one.place.iter().rev().map(|(_, name)| name.as_ref()).find(|name| !name.is_empty());
    !field.is_some_and(|field| NOT_PATHS.contains(&field))
}

/// What the text between two quotes of a `.ron` file says, read as `ron` does;
/// as it's written if it can't be read.
pub fn unescape(inside: &str) -> Cow<'_, str> {
    let read = inside.contains('\\').then(|| ron::from_str(&format!("\"{inside}\"")).ok()).flatten();
    read.map_or(Cow::Borrowed(inside), Cow::Owned)
}

/// Every text in quotes of `text`, a `.ron` file's, but those in comments. Reads
/// on through what isn't right, so a file with a mistake in it is followed too.
pub fn quoted(text: &str) -> Vec<Quoted<'_>> {
    let bytes = text.as_bytes();
    let find = |what: &str, from: usize| text.get(from..).and_then(|rest| rest.find(what)).map_or(bytes.len(), |at| from + at);
    let mut found: Vec<Quoted> = Vec::new();
    let none = Cow::Borrowed("");
    let (mut place, mut brackets) = (vec![(0, none.clone())], 0);
    // The last word or text in quotes, and whether that's the last of `found`.
    let (mut last, mut last_is_quoted) = (none.clone(), false);
    let mut at = 0;
    while at < bytes.len() {
        let next = bytes.get(at + 1).copied().unwrap_or(0);
        match bytes[at] {
            b'/' if next == b'/' => at = find("\n", at),
            b'/' if next == b'*' => {
                let mut depth = 1;
                at += 2;
                while depth > 0 && at < bytes.len() {
                    let (close, open) = (find("*/", at), find("/*", at));
                    depth = if open < close { depth + 1 } else { depth - 1 };
                    at = close.min(open) + 2;
                }
            }
            b'"' => {
                let start = at + 1;
                at = start;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                let end = at.min(bytes.len());
                let says = unescape(text.get(start..end).unwrap_or(""));
                (last, last_is_quoted) = (says.clone(), true);
                found.push(Quoted { inside: start..end, says, raw: false, is_name: false, place: place.clone() });
                at += 1;
            }
            // r"..." and r#"..."#.
            b'r' if text[at + 1..].trim_start_matches('#').starts_with('"') => {
                let hashes = text[at + 1..].len() - text[at + 1..].trim_start_matches('#').len();
                let start = at + 1 + hashes + 1;
                let end = find(&format!("\"{}", "#".repeat(hashes)), start);
                let says = Cow::Borrowed(&text[start..end]);
                (last, last_is_quoted) = (says.clone(), true);
                found.push(Quoted { inside: start..end, says, raw: true, is_name: false, place: place.clone() });
                at = end + 1 + hashes;
            }
            // '"' is a character, not where a text starts.
            b'\'' if next == b'\\' => at = find("'", at + 3) + 1,
            b'\'' => {
                let after = text[at + 1..].chars().next().map_or(0, char::len_utf8);
                at += 1 + if bytes.get(at + 1 + after) == Some(&b'\'') { after + 1 } else { 0 };
            }
            b'(' | b'[' | b'{' => {
                brackets += 1;
                place.push((brackets, none.clone()));
                last = none.clone();
                at += 1;
            }
            b')' | b']' | b'}' => {
                if place.len() > 1 {
                    place.pop();
                }
                at += 1;
            }
            b',' => {
                place.last_mut().unwrap().1 = none.clone();
                at += 1;
            }
            b':' => {
                place.last_mut().unwrap().1 = last.clone();
                if last_is_quoted {
                    found.last_mut().unwrap().is_name = true;
                }
                at += 1;
            }
            c if c.is_ascii_alphanumeric() || c == b'_' => {
                let start = at;
                while bytes.get(at).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                    at += 1;
                }
                (last, last_is_quoted) = (Cow::Borrowed(&text[start..at]), false);
            }
            _ => at += 1,
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_in_quotes_but_not_in_comments_with_names_and_raw_ones_marked() {
        let text = "// \"Sounds/gone.wav\"\n(texture: Some(\"Textures/a.png\"), fields: {\"open_sound\": \"Sounds/Doors\", \"line\": r#\"say \"hi\"\"#}, name: \"Kid\\'s Bed\", c: '\"')";
        let all = quoted(text);
        let says: Vec<&str> = all.iter().map(|one| one.says.as_ref()).collect();
        assert_eq!(says, ["Textures/a.png", "open_sound", "Sounds/Doors", "line", "say \"hi\"", "Kid's Bed"]);
        assert_eq!(all.iter().map(|one| one.is_name).collect::<Vec<_>>(), [false, true, false, true, false, false]);
        assert!(all[4].raw && !all[0].raw);
        assert!(all[0].place.iter().any(|(_, name)| name == "texture"), "what it's in");
        let maybe: Vec<bool> = all.iter().map(may_be_path).collect();
        assert_eq!(maybe, [true, false, true, false, true, false], "not a name, nor an object's");
        let level = r#"(objects: [(name: "Lights", folder: "Lights", tags: ["Sounds"], kind: Model(path: "Lights/lamp.glb"),
            actor: Some((class: "Lamp", fields: {"name": "Lights/bulb.wav", "names": ["Sounds/a.wav"]})))])"#;
        let paths: Vec<String> = quoted(level).iter().filter(|one| may_be_path(one)).map(|one| one.says.to_string()).collect();
        assert_eq!(paths, ["Lights/lamp.glb", "Lights/bulb.wav", "Sounds/a.wav"]);
    }

    /// A shader's `#import`s of files: in quotes, followed by `::` (read as a name, as
    /// in a `.ron` file); not those in comments.
    #[test]
    fn a_shaders_imports_of_files_are_in_quotes() {
        let shader = "#import \"Shaders/common.wgsl\"::{tint, wave}\n// #import \"Shaders/old.wgsl\"::x\n#import bevy_pbr::forward_io\n/* \"no\" */ fn f() -> f32 { return 1.0; }";
        let says: Vec<String> = quoted(shader).into_iter().map(|one| one.says.into_owned()).collect();
        assert_eq!(says, ["Shaders/common.wgsl"]);
    }
}
