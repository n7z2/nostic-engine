//! Where assets are used: Unreal's referencers (the "used by" check when
//! deleting, Replace References, the Reference Viewer).
//!
//! Files refer to each other by path in quotes. Levels, prefabs, data assets, materials
//! (their texture) and Animation States files (only their Preview Model) use
//! the path in `assets/` (`"Meshes/sofa.glb"`, or a folder of sounds,
//! `"Sounds/Doors/Open"`); a `.gltf` uses the path from its own folder
//! (`"plaster.png"`, `"../Shared/wood.png"`). The open level and the defaults
//! of classes and kinds of data, written in code, are checked too. A game component's
//! text on a level's object is read by Bevy's reflection: only its asset fields
//! (`#[reflect(@AssetKind::Sound)]`) name files, and their defaults are checked too.
//!
//! Objects of the level name each other by name (TV > Camera, class fields
//! naming an object): a renamed object's names follow it ([`rename_object`]).

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
};

use bevy::prelude::*;
use nos_engine::{
    actor::{DataRegistry, FieldList, DATA_EXTENSION},
    anim::{sequence::SEQUENCE_EXTENSION, states::STATES_EXTENSION},
    game_state::{default_game_component, for_each_asset_path, game_component_names, read_game_component, write_game_component},
    level::{apply_object, collect_level, object_data, CurrentLevel},
    material::{BLOCK_GROUP_EXTENSION, MATERIAL_EXTENSION},
    prelude::*,
};

use crate::{
    content::{after_move, file_name, join, parent},
    history::{rebuild_object, EditorHistory},
};

/// Something that uses an asset.
#[derive(Clone, Debug, PartialEq)]
pub enum Referencer {
    /// A level, prefab, data asset or model in `assets/`, and how many times.
    File { path: String, uses: usize },
    /// The level open in the editor, where it uses it differently from its
    /// file (changes not saved yet).
    OpenLevel { name: String, uses: usize },
    /// The default value of a class's field, written in its code. Replace
    /// References can't change it.
    ClassDefault { class: String, field: String },
    /// The default value of a game component's asset field, written in its code
    /// (`ease.sound` for one inside a struct). Replace References can't change it.
    ComponentDefault { component: String, field: String },
}

impl Referencer {
    /// Replace and Delete changes it.
    pub fn can_replace(&self) -> bool {
        !matches!(self, Self::ClassDefault { .. } | Self::ComponentDefault { .. })
    }
}

fn is_gltf(file: &str) -> bool {
    file.to_ascii_lowercase().ends_with(".gltf")
}

/// Whether this file can name other assets. (Not import settings: those are only of the
/// file they're named after, and go where it goes, `content`.)
pub fn can_refer(file: &str) -> bool {
    let name = file.to_ascii_lowercase();
    [LEVEL_EXTENSION, PREFAB_EXTENSION, DATA_EXTENSION, STATES_EXTENSION, SEQUENCE_EXTENSION, MATERIAL_EXTENSION, BLOCK_GROUP_EXTENSION]
        .iter()
        .any(|ending| name.ends_with(&format!(".{ending}")))
        || is_gltf(&name)
}

/// The files in `assets/` that can name others, as paths in it.
pub fn referencing_files(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, at: &str, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = join(at, &name);
            if name.starts_with('.') {
                continue;
            }
            if entry.path().is_dir() {
                walk(&entry.path(), &path, found);
            } else if can_refer(&name) {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(root, "", &mut found);
    found.sort();
    found
}

/// `path` as seen from `folder`: `"../Shared/wood.png"`.
pub fn relative(folder: &str, path: &str) -> String {
    let (mut from, mut to): (Vec<&str>, Vec<&str>) = (
        folder.split('/').filter(|p| !p.is_empty()).collect(),
        path.split('/').filter(|p| !p.is_empty()).collect(),
    );
    while !from.is_empty() && !to.is_empty() && from[0] == to[0] {
        from.remove(0);
        to.remove(0);
    }
    let mut parts = vec![".."; from.len()];
    parts.extend(to);
    parts.join("/")
}

/// Each way the `.gltf` `file` may write `from`, with how it then writes `to`:
/// none if it can't name one of them (it doesn't name its own folder or what's
/// above it). Some exporters write spaces as %20: that way stays %20.
fn ways(file: &str, from: &str, to: &str) -> Vec<(String, String)> {
    let seen = |path: &str| {
        let seen = relative(parent(file), path);
        (!seen.is_empty() && !seen.split('/').all(|p| p == "..")).then_some(seen)
    };
    let (Some(from), Some(to)) = (seen(from), seen(to)) else { return Vec::new() };
    let mut ways = vec![(from.clone(), to.clone())];
    if from.contains(' ') {
        ways.push((from.replace(' ', "%20"), to.replace(' ', "%20")));
    }
    ways
}

/// The fields of the game's classes and kinds of data whose text is no path of
/// an asset, so it stays when a folder of that name is renamed. What isn't known
/// (a class or a field the game no longer has) is taken to be one.
#[derive(Default)]
pub struct NotPaths {
    /// Of a class: those that name an object of the level.
    classes: BTreeMap<String, BTreeSet<String>>,
    /// Of a kind of data: all but those said to be an asset and data assets.
    data: BTreeMap<String, BTreeSet<String>>,
}

impl NotPaths {
    pub fn of(world: &World) -> Self {
        let mut found = Self::default();
        if let Some(classes) = world.get_resource::<ActorRegistry>() {
            let names = |class: &FieldList| class.objects.keys().cloned().collect();
            found.classes = classes.0.iter().map(|(name, class)| (name.clone(), names(&class.fields))).collect();
        }
        if let Some(kinds) = world.get_resource::<DataRegistry>() {
            let plain = |list: &FieldList| {
                let names = list.defaults.iter().map(|(name, _)| name);
                names.filter(|name| list.info(name).asset.is_none() && !list.data.contains_key(*name)).cloned().collect()
            };
            found.data = kinds.0.iter().map(|(name, kind)| (name.clone(), plain(&kind.fields))).collect();
        }
        found
    }

    /// Takes the fields that name objects out of `actor`, to be put back once
    /// its paths are corrected (`actor.fields.extend`).
    pub fn take_names(&self, actor: &mut ActorData) -> BTreeMap<String, ron::Value> {
        let names = self.classes.get(&actor.class).into_iter().flatten();
        names.filter_map(|field| actor.fields.remove_entry(field)).collect()
    }
}

/// A text in quotes of a `.ron` file.
struct Quoted<'a> {
    /// What's between the quotes, as it's written there.
    inside: Range<usize>,
    /// What that says: `Kid's Bed` for `Kid\'s Bed`.
    says: Cow<'a, str>,
    /// Written as `r"..."`: nothing in it is read otherwise than it's written.
    raw: bool,
    /// It's the name of what comes after it (`"picture": ...`).
    is_name: bool,
    /// What each bracket it's in says before its `:` there, outermost first (""
    /// for nothing), with a number of its own for each bracket.
    place: Vec<(usize, Cow<'a, str>)>,
}

/// What the text between two quotes of a `.ron` file says, read as `ron` does;
/// as it's written if it can't be read.
fn unescape(inside: &str) -> Cow<'_, str> {
    let read = inside.contains('\\').then(|| ron::from_str(&format!("\"{inside}\"")).ok()).flatten();
    read.map_or(Cow::Borrowed(inside), Cow::Owned)
}

/// `text` as `ron` writes it between two quotes: `Kid\'s Bed`.
fn escape(text: &str) -> String {
    let quoted = ron::to_string(text).unwrap_or_default();
    quoted.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).unwrap_or(text).to_owned()
}

/// Every text in quotes of `text`, a `.ron` file's, but those in comments. Reads
/// on through what isn't right, so a file with a mistake in it is followed too.
fn quoted(text: &str) -> Vec<Quoted<'_>> {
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

/// What a level or prefab says in quotes that is no asset's path, also in a list
/// or a `Some(...)`. All else [`LevelObjectData::asset_paths_mut`] gives; a test
/// compares the two for every text a level can have.
const NAMES: [&str; 22] = [
    "autoplay", "camera", "class", "event", "filter", "folder", "folders", "group", "hud_class", "kind", "mesh", "name",
    "object", "only_tag", "player_class", "point", "responses", "rules_class", "tags", "to", "values", "vectors",
];

/// The texts of `text`, a `.ron` file's, that are the path `path`, or that of
/// something inside it. Only where a path can be: not the name of a field, a
/// class or a kind of data, nor a text that's none (`not`).
fn paths_in<'a>(text: &'a str, path: &str, not: &NotPaths) -> Vec<Quoted<'a>> {
    let all = quoted(text);
    let can_be_path = |one: &Quoted| {
        if one.is_name {
            return false;
        }
        // The game's own components on an object (`game_components: {"Hatch": "(...)"}`),
        // their text Bevy's reflection's: their asset fields are found by reading it
        // ([`component_texts`]), not as texts in quotes of the level.
        if one.place.iter().any(|(_, name)| name == "game_components") {
            return false;
        }
        // A field of a class (`class: "Door", fields: {...}`) or of a data asset.
        if let Some(fields) = one.place.iter().position(|(_, name)| *name == "fields") {
            let field = one.place.get(fields + 1).map_or("", |(_, name)| name);
            // What's beside `fields`, in the same brackets.
            let says = |what: &str| {
                let here = (one.place[fields].0, Cow::Borrowed(what));
                let said = all.iter().find(|q| !q.is_name && q.place.len() == fields + 1 && q.place.last() == Some(&here));
                said.map(|said| said.says.as_ref())
            };
            let plain = match (says("kind"), says("class")) {
                (Some(kind), _) => not.data.get(kind),
                (None, Some(class)) => not.classes.get(class),
                _ => None,
            };
            return !plain.is_some_and(|fields| fields.contains(field));
        }
        let name = one.place.iter().rev().map(|(_, name)| name.as_ref()).find(|name| !name.is_empty());
        // A data asset's kind, where a level has brackets.
        let is_kind = one.place.last().is_some_and(|(_, name)| name == "kind");
        !is_kind && !name.is_some_and(|name| NAMES.contains(&name))
    };
    let found: Vec<bool> = all.iter().map(|one| is_in(&one.says, path) && can_be_path(one)).collect();
    all.into_iter().zip(found).filter_map(|(one, found)| found.then_some(one)).collect()
}

/// The texts of `file`, a `.ron` file's `text`, that are the path `path` or that of
/// something inside it ([`paths_in`]): of an Animation States file only its Preview
/// Model, the rest being names of its states, values and clips; of a sequence only its
/// sounds, the rest being names of objects, cameras, clips and events, and lines.
fn paths_of<'a>(file: &str, text: &'a str, path: &str, not: &NotPaths) -> Vec<Quoted<'a>> {
    let mut found = paths_in(text, path, not);
    let field = |one: &Quoted| one.place.iter().rev().map(|(_, name)| name.as_ref()).find(|name: &&str| !name.is_empty()).map(str::to_owned);
    let file = file.to_ascii_lowercase();
    if file.ends_with(&format!(".{STATES_EXTENSION}")) {
        found.retain(|one| field(one).as_deref() == Some("preview_model"));
    } else if file.ends_with(&format!(".{SEQUENCE_EXTENSION}")) {
        found.retain(|one| field(one).as_deref() == Some("sound"));
    }
    found
}

/// Times the text of `file` names `path` or something inside it.
pub fn uses_in(file: &str, text: &str, path: &str, not: &NotPaths) -> usize {
    if !is_gltf(file) {
        let in_components: usize = component_texts(text).iter().map(|(one, name)| component_paths(name, &one.says).iter().filter(|p| is_in(p, path)).count()).sum();
        return paths_of(file, text, path, not).len() + in_components;
    }
    ways(file, path, path)
        .iter()
        .map(|(way, _)| text.matches(&format!("\"{way}\"")).count() + text.matches(&format!("\"{way}/")).count())
        .sum()
}

/// The text of `file` with `from` (or what's inside it) named `to` instead,
/// written as `ron` writes it, all else as it was.
pub fn retarget(file: &str, text: &str, from: &str, to: &str, not: &NotPaths) -> String {
    let mut new = text.to_owned();
    if !is_gltf(file) {
        // Each place written once, from the last back, so the places before stay.
        let mut changes: Vec<(Range<usize>, String)> = paths_of(file, text, from, not)
            .into_iter()
            .map(|one| {
                let rest = &one.says[from.len()..];
                let is_plain = one.says == text[one.inside.clone()];
                let written = match (one.raw, is_plain) {
                    (true, _) => format!("{to}{rest}"),
                    (false, true) => format!("{}{rest}", escape(to)),
                    (false, false) => format!("{}{}", escape(to), escape(rest)),
                };
                (one.inside, written)
            })
            .collect();
        for (one, name) in component_texts(text) {
            if let Some(corrected) = retargeted_component(&name, &one.says, from, to) {
                changes.push((one.inside.clone(), if one.raw { corrected } else { escape(&corrected) }));
            }
        }
        changes.sort_by_key(|(inside, _)| std::cmp::Reverse(inside.start));
        for (inside, written) in changes {
            new.replace_range(inside, &written);
        }
        return new;
    }
    for (from, to) in ways(file, from, to) {
        new = new
            .replace(&format!("\"{from}\""), &format!("\"{to}\""))
            .replace(&format!("\"{from}/"), &format!("\"{to}/"));
    }
    new
}

/// The texts of `text` (a level's or a prefab's) that are a game component on an object
/// (`game_components: {"Hatch": "(...)"}`), with the component's name.
fn component_texts(text: &str) -> Vec<(Quoted<'_>, String)> {
    quoted(text)
        .into_iter()
        .filter_map(|one| {
            let name = match one.place.as_slice() {
                [.., (_, within), (_, name)] if !one.is_name && within == "game_components" => name.to_string(),
                _ => return None,
            };
            Some((one, name))
        })
        .collect()
}

/// The files the game component `name`'s asset fields name in `text`, as a level keeps
/// it; none for one this program doesn't have or can't read.
fn component_paths(name: &str, text: &str) -> Vec<String> {
    let Ok(mut value) = read_game_component(name, text) else { return Vec::new() };
    let mut paths = Vec::new();
    for_each_asset_path(value.as_partial_reflect_mut(), |_, _, path| paths.push(path.clone()));
    paths
}

/// The game component `name`'s `text` with its asset fields that name `from` (or
/// something inside it) naming `to`, written as the level writes it; `None` where none
/// does, or for one this program doesn't have or can't read (kept as it is).
fn retargeted_component(name: &str, text: &str, from: &str, to: &str) -> Option<String> {
    let mut value = read_game_component(name, text).ok()?;
    let mut changed = false;
    for_each_asset_path(value.as_partial_reflect_mut(), |_, _, path| {
        if let Some(new) = after_move(path, from, to) {
            *path = new;
            changed = true;
        }
    });
    changed.then(|| write_game_component(value.as_partial_reflect()).ok()).flatten()
}

/// Makes an object's game components (as a level keeps them, by name) name `to` where
/// their asset fields named `from` or something inside it. Gives whether one changed.
pub fn retarget_game_components(components: &mut BTreeMap<String, String>, from: &str, to: &str) -> bool {
    let mut changed = false;
    for (name, text) in components.iter_mut() {
        if let Some(corrected) = retargeted_component(name, text, from, to) {
            *text = corrected;
            changed = true;
        }
    }
    changed
}

/// [`retarget_game_components`] for an object's own game components and each of its
/// components' (`LevelObjectData::game_component_maps_mut`). Gives whether one changed.
pub fn retarget_objects_game_components(data: &mut LevelObjectData, from: &str, to: &str) -> bool {
    data.game_component_maps_mut().into_iter().fold(false, |any, components| retarget_game_components(components, from, to) | any)
}

/// The game's components whose asset fields name `path` (or something inside it) by
/// default, each field once.
fn component_defaults_using(path: &str) -> Vec<Referencer> {
    let mut found = Vec::new();
    for name in game_component_names() {
        let Some(mut value) = default_game_component(name) else { continue };
        for_each_asset_path(value.as_partial_reflect_mut(), |_, field, file| {
            let one = Referencer::ComponentDefault { component: name.to_owned(), field: field.to_owned() };
            if is_in(file, path) && !found.contains(&one) {
                found.push(one);
            }
        });
    }
    found
}

/// Inside `path`, or `path` itself.
pub fn is_in(item: &str, path: &str) -> bool {
    after_move(item, path, "").is_some()
}

/// Files in `assets/` that use `path` or something inside it, with how many
/// times; leaving out those inside `path`, which go with it.
pub fn referencers_on_disk(root: &Path, path: &str, not: &NotPaths) -> Vec<(String, usize)> {
    referencing_files(root)
        .into_iter()
        .filter(|file| !is_in(file, path))
        .filter_map(|file| {
            let text = std::fs::read_to_string(root.join(&file)).ok()?;
            let uses = uses_in(&file, &text, path, not);
            (uses > 0).then_some((file, uses))
        })
        .collect()
}

/// The files to write (each whole, or not at all: `write_safely`) so that what names `from` names `to`, prepared before
/// anything is touched. `.gltf` files inside `from` are left: what they name
/// beside them comes along.
pub fn retarget_on_disk(root: &Path, from: &str, to: &str, not: &NotPaths) -> Result<Vec<(PathBuf, String)>, String> {
    let mut changed = Vec::new();
    for file in referencing_files(root) {
        if is_gltf(&file) && is_in(&file, from) {
            continue;
        }
        let path = root.join(&file);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("Can't read {file}: {e}"))?;
        let corrected = retarget(&file, &text, from, to, not);
        if corrected != text {
            changed.push((path, corrected));
        }
    }
    Ok(changed)
}

/// A field's default, if it's the path of something in `path`.
fn names(value: &ron::Value, path: &str) -> bool {
    match value {
        ron::Value::String(text) => is_in(text, path),
        ron::Value::Option(Some(inner)) => names(inner, path),
        ron::Value::Seq(items) => items.iter().any(|item| names(item, path)),
        ron::Value::Map(map) => map.iter().any(|(_, item)| names(item, path)),
        _ => false,
    }
}

/// Classes (or kinds of data) whose fields name `path` (or something inside it) by default: each
/// class's name with its fields' defaults, as [`ActorRegistry`] has them; `not`
/// the fields of each that are no path ([`NotPaths`]).
pub fn class_defaults_using<'a>(
    classes: impl IntoIterator<Item = (&'a String, &'a [(String, ron::Value)])>,
    path: &str,
    not: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<Referencer> {
    let mut found = Vec::new();
    for (class, defaults) in classes {
        for (field, value) in defaults {
            let is_plain = not.get(class).is_some_and(|fields| fields.contains(field));
            if !is_plain && names(value, path) {
                found.push(Referencer::ClassDefault { class: class.clone(), field: field.clone() });
            }
        }
    }
    found
}

/// The open level's file, as a path in `assets/`.
pub fn open_level_file(world: &World, root: &Path) -> Option<String> {
    let path = world.get_resource::<CurrentLevel>()?.path.clone()?;
    let (path, root) = (path.canonicalize().unwrap_or(path), root.canonicalize().ok()?);
    let inside = path.strip_prefix(root).ok()?;
    Some(inside.to_string_lossy().replace('\\', "/"))
}

/// Times the open level names `path` or something inside it, as it is now.
pub fn uses_in_open_level(world: &mut World, path: &str) -> usize {
    let level = collect_level(world, "Open");
    ron::to_string(&level).map_or(0, |text| uses_in("Open.level.ron", &text, path, &NotPaths::of(world)))
}

/// Everything that uses `path` or something inside it: files, the open level
/// where it differs from its file, and class defaults.
pub fn referencers(world: &mut World, root: &Path, path: &str) -> Vec<Referencer> {
    let not = NotPaths::of(world);
    let mut on_disk = referencers_on_disk(root, path, &not);
    let open = open_level_file(world, root);
    let in_memory = uses_in_open_level(world, path);
    // Open data assets with unsaved changes, as they are now.
    if let Some(state) = world.get_resource::<crate::ui::EditorState>() {
        for (file, text) in state.data.unsaved_texts().into_iter().filter(|(file, _)| !is_in(file, path)) {
            let uses = uses_in(&file, &text, path, &not);
            match on_disk.iter_mut().find(|(found, _)| *found == file) {
                Some((_, saved)) => *saved = uses.max(*saved),
                None if uses > 0 => on_disk.push((file, uses)),
                None => {}
            }
        }
    }
    let saved = on_disk.iter().find(|(file, _)| Some(file) == open.as_ref()).map_or(0, |(_, uses)| *uses);
    let mut found: Vec<Referencer> =
        on_disk.into_iter().map(|(path, uses)| Referencer::File { path, uses }).collect();
    if in_memory != saved {
        let name = world.get_resource::<CurrentLevel>().map_or_else(String::new, |c| c.name.clone());
        found.insert(0, Referencer::OpenLevel { name, uses: in_memory });
    }
    if let Some(classes) = world.get_resource::<ActorRegistry>() {
        let defaults = classes.0.iter().map(|(name, class)| (name, class.defaults.as_slice()));
        found.extend(class_defaults_using(defaults, path, &not.classes));
    }
    if let Some(kinds) = world.get_resource::<DataRegistry>() {
        let defaults = kinds.0.iter().map(|(name, kind)| (name, kind.fields.defaults.as_slice()));
        found.extend(class_defaults_using(defaults, path, &not.data));
    }
    found.extend(component_defaults_using(path));
    found
}

/// Makes the open level and its undo steps name `to` where they named `from`. Returns how many objects changed.
pub fn retarget_open_level(world: &mut World, from: &str, to: &str) -> usize {
    let not = NotPaths::of(world);
    // Gives whether anything changed.
    let correct = |data: &mut LevelObjectData| {
        let names = data.actor.as_mut().map(|actor| not.take_names(actor));
        let mut any = false;
        for path in data.asset_paths_mut() {
            if let Some(new) = after_move(path, from, to) {
                *path = new;
                any = true;
            }
        }
        if let Some(actor) = &mut data.actor {
            actor.fields.extend(names.unwrap_or_default());
        }
        retarget_objects_game_components(data, from, to) || any
    };
    let objects: Vec<Entity> = world
        .query_filtered::<Entity, nos_engine::level::InLevel>()
        .iter(world)
        .collect();
    let mut changed = 0;
    for entity in objects {
        let Some(mut data) = world.get_entity(entity).ok().and_then(object_data) else { continue };
        if !correct(&mut data) {
            continue;
        }
        changed += 1;
        if !apply_object(world, entity, &data) {
            rebuild_object(world, entity, &data);
        }
    }
    if let Some(mut history) = world.get_resource_mut::<EditorHistory>() {
        history.for_each_object(|data| {
            correct(data);
        });
    }
    changed
}

/// Renames a level object, and every name of it the level keeps (see
/// [`follow_rename`]): together one undo step, as the history sees them change
/// in one frame.
pub fn rename_object(world: &mut World, entity: Entity, name: &str) {
    let Some(old) = world.get::<Name>(entity).map(|n| n.as_str().to_owned()) else { return };
    world.entity_mut(entity).insert(Name::new(name.to_owned()));
    follow_rename(world, &old, name);
}

/// After an object called `from` was renamed `to`: every name of it the level
/// keeps changes too (TV > Camera, class fields that name an object, also in
/// arrays, game components on an object's components), as Unreal's references follow an actor; ours are names (the user's
/// choice, kept in the level file). Left alone where another object is still
/// called `from`, as which one they meant can't be told, and where another
/// object is already called `to`, so they don't silently move onto it (they
/// show orange instead). Called after the rename. Gives how many objects
/// changed.
pub fn follow_rename(world: &mut World, from: &str, to: &str) -> usize {
    if from == to || from.is_empty() {
        return 0;
    }
    let mut query = world.query_filtered::<(Entity, &Name), nos_engine::level::InLevel>();
    let objects: Vec<(Entity, String)> = query.iter(world).map(|(e, n)| (e, n.as_str().to_owned())).collect();
    let called = |wanted: &str| objects.iter().filter(|(_, name)| name == wanted).count();
    // The renamed object is called `to` now.
    if called(from) > 0 || called(to) > 1 {
        return 0;
    }
    if !world.contains_resource::<ActorRegistry>() {
        world.init_resource::<ActorRegistry>();
    }
    world.resource_scope(|world, classes: Mut<ActorRegistry>| {
        let mut changed = 0;
        for (entity, _) in objects {
            let Some(mut data) = world.get_entity(entity).ok().and_then(object_data) else { continue };
            let mut any = false;
            for name in data.object_names_mut(&classes).into_iter().filter(|n| n.as_str() == from) {
                *name = to.to_owned();
                any = true;
            }
            // Its components' game components keep the names they were read with
            // (the object's own are written from its entity, by its objects' names).
            let renamed = |old: &str| (old == from).then(|| to.to_owned());
            for component in &mut data.components {
                any |= nos_engine::game_state::rename_objects(&mut component.game_components, &renamed);
            }
            if any {
                changed += 1;
                apply_object(world, entity, &data);
            }
        }
        changed
    })
}

/// What a referencer is called in a list.
pub fn describe(referencer: &Referencer) -> (String, String) {
    match referencer {
        Referencer::File { path, uses } => (file_name(path).to_owned(), format!("{path} · used {uses}×")),
        Referencer::OpenLevel { name, uses } => {
            (format!("{name} (open)"), format!("The level open now, not saved · used {uses}×"))
        }
        Referencer::ClassDefault { class, field } => {
            (format!("{class}.{field}"), "A class's default, in its code: change it there".to_owned())
        }
        Referencer::ComponentDefault { component, field } => {
            (format!("{component}.{field}"), "A game component's default, in its code: change it there".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    macro_rules! whole_numbers {
        ($($name:ident)*) => {
            $(fn $name<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
                v.visit_u8(1)
            })*
        };
    }

    #[test]
    fn paths_seen_from_a_folder() {
        assert_eq!(relative("texture_test/10", "texture_test/10/bed.bin"), "bed.bin");
        assert_eq!(relative("Meshes/Kitchen", "Textures/Shared/wood.png"), "../../Textures/Shared/wood.png");
        assert_eq!(relative("", "a.png"), "a.png");
    }

    #[test]
    fn import_settings_use_nothing() {
        let refers = ["a.level.ron", "a.prefab.ron", "a.data.ron", "a.gltf", "a.glb", "a.gltf.import.ron", "a.data.ron.import.ron", "a.states.ron"].map(can_refer);
        assert_eq!(refers, [true, true, true, true, false, false, false, true]);
    }

    /// An Animation States file names its Preview Model; its states, values and clips
    /// are names, even one that's also a folder's. A level names one by its Animation States.
    #[test]
    fn animation_states_name_their_preview_model_and_levels_name_them() {
        let states = r#"(start: "Meshes", preview_model: "Meshes/Man.glb", states: [(name: "Meshes", plays: Clip("Meshes"))], transitions: [(to: "Meshes")])"#;
        let (file, not) = ("Characters/Man.states.ron", NotPaths::default());
        assert_eq!(uses_in(file, states, "Meshes/Man.glb", &not), 1);
        assert_eq!(uses_in(file, states, "Meshes", &not), 1, "the folder its model is in, not its states");
        let moved = retarget(file, states, "Meshes", "Models", &not);
        assert_eq!(moved, states.replace(r#""Meshes/Man.glb""#, r#""Models/Man.glb""#));
        let level = r#"(name: "Man", kind: Model(path: "Meshes/Man.glb"), animation_states: "Characters/Man.states.ron", components: [(name: "Body", animation_states: "Characters/Man.states.ron")])"#;
        assert_eq!(uses_in("A.level.ron", level, "Characters/Man.states.ron", &not), 2);
        let moved = retarget("A.level.ron", level, "Characters/Man.states.ron", "Characters/Walker.states.ron", &not);
        assert_eq!(moved.matches("Characters/Walker.states.ron").count(), 2);
    }

    /// A game component's text on a level's object (`game_components`) is Bevy's
    /// reflection's, never taken for a file's path: a path in it (its name, a text field)
    /// isn't found by Where It's Used nor changed when the file moves, while the object's
    /// own model still is.
    #[test]
    fn a_game_components_text_is_never_taken_for_a_path() {
        let level = r#"(name: "Door", kind: Model(path: "Meshes/Door.glb"), game_components: {"Meshes/Door.glb": "(open: false, model: \"Meshes/Door.glb\")", "Swing": "(note: \"Meshes/Door.glb\")"})"#;
        let not = NotPaths::default();
        assert_eq!(uses_in("A.level.ron", level, "Meshes/Door.glb", &not), 1, "only its model");
        assert_eq!(uses_in("A.level.ron", level, "Meshes", &not), 1, "only its model's folder");
        let moved = retarget("A.level.ron", level, "Meshes/Door.glb", "Models/Door.glb", &not);
        assert_eq!(moved, level.replacen(r#"path: "Meshes/Door.glb""#, r#"path: "Models/Door.glb""#, 1));
    }

    /// A game component whose fields say they name files.
    #[derive(Component, Reflect, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Chime {
        #[reflect(@nos_engine::game_state::AssetKind::Sound)]
        sound: String,
        /// No file, though it says one.
        note: String,
        #[reflect(@nos_engine::game_state::AssetKind::Texture)]
        posters: Vec<String>,
    }

    impl Default for Chime {
        fn default() -> Self {
            Self { sound: "Sounds/Bells/Chime.wav".into(), note: String::new(), posters: Vec::new() }
        }
    }

    fn chime_level(chime: &Chime) -> String {
        App::new().register_game_component::<Chime>();
        let mut object = LevelObjectData::new("Door", Transform::IDENTITY, ObjectKind::Empty);
        object.game_components.insert("Chime".into(), write_game_component(chime.as_partial_reflect()).unwrap());
        let mut level = nos_engine::level::Level::empty("A");
        level.objects.push(object);
        ron::ser::to_string_pretty(&level, default()).unwrap()
    }

    fn chime_in(level: &str) -> Chime {
        let level: nos_engine::level::Level = ron::from_str(level).unwrap();
        let door = level.objects.iter().find(|object| object.name == "Door").unwrap();
        let read = read_game_component("Chime", &door.game_components["Chime"]).unwrap();
        read.downcast_ref::<Chime>().unwrap().clone()
    }

    /// A game component's asset fields name files, in a list too: Where It's Used finds
    /// them and a move corrects them (the component written as the level writes it), its
    /// other texts left alone; the defaults of its asset fields are a component's
    /// default, which Replace can't change.
    #[test]
    fn a_game_components_asset_fields_name_files() {
        let chime = Chime { sound: "Sounds/Doors/Open".into(), note: "Sounds/Doors/Open".into(), posters: vec!["Textures/a.png".into(), "Sounds/Doors/b.png".into()] };
        let level = chime_level(&chime);
        let not = NotPaths::default();
        assert_eq!(uses_in("A.level.ron", &level, "Sounds/Doors/Open", &not), 1, "not its note");
        assert_eq!(uses_in("A.level.ron", &level, "Sounds/Doors", &not), 2, "in a list too");
        assert_eq!(uses_in("A.level.ron", &level, "Textures/a.png", &not), 1);
        let moved = retarget("A.level.ron", &level, "Sounds/Doors", "Sounds/Gates", &not);
        let expected = Chime { sound: "Sounds/Gates/Open".into(), posters: vec!["Textures/a.png".into(), "Sounds/Gates/b.png".into()], ..chime.clone() };
        assert_eq!(chime_in(&moved), expected);
        assert_eq!(moved, chime_level(&expected), "all else as it was");
        assert_eq!(retarget("A.level.ron", &level, "Sounds/Bells", "Sounds/Gates", &not), level, "nothing it names");

        let mut components = BTreeMap::from([("Chime".to_owned(), write_game_component(chime.as_partial_reflect()).unwrap())]);
        components.insert("NotInThisGame".into(), "(sound: \"Sounds/Doors/Open\")".into());
        assert!(retarget_game_components(&mut components, "Sounds/Doors/Open", "Sounds/Shut"));
        assert_eq!(components["NotInThisGame"], "(sound: \"Sounds/Doors/Open\")", "one this program doesn't have is kept");
        assert!(!retarget_game_components(&mut components, "Sounds/Doors/Open", "Sounds/Shut"), "nothing left to change");

        let found = component_defaults_using("Sounds/Bells");
        assert_eq!(found, [Referencer::ComponentDefault { component: "Chime".into(), field: "sound".into() }]);
        assert!(!found[0].can_replace());
        assert_eq!(describe(&found[0]).0, "Chime.sound");
        assert!(component_defaults_using("Textures").is_empty());
    }

    /// A material made from a model's own names a texture packed in it
    /// (`chair.glb#Texture0`): it uses the model, and follows it moved or renamed.
    #[test]
    fn a_texture_packed_in_a_model_goes_with_it() {
        use nos_engine::material::MaterialAsset;
        let material = MaterialAsset { texture: Some("Meshes/chair.glb#Texture0".into()), ..default() }.to_text();
        let (file, not) = ("Materials/Chair Wood.material.ron", NotPaths::default());
        assert_eq!(uses_in(file, &material, "Meshes/chair.glb", &not), 1);
        assert_eq!(uses_in(file, &material, "Meshes", &not), 1, "and its folder");
        assert_eq!(uses_in(file, &material, "Meshes/chair.gl", &not), 0);
        let renamed = retarget(file, &material, "Meshes/chair.glb", "Meshes/stool.glb", &not);
        assert_eq!(MaterialAsset::from_text(&renamed).unwrap().texture.as_deref(), Some("Meshes/stool.glb#Texture0"));
        let moved = retarget(file, &material, "Meshes", "Models", &not);
        assert_eq!(MaterialAsset::from_text(&moved).unwrap().texture.as_deref(), Some("Models/chair.glb#Texture0"));
        assert_eq!(crate::content::after_move("Meshes/chair.glb#Texture0", "Meshes/chair.glb", "Meshes/stool.glb").as_deref(), Some("Meshes/stool.glb#Texture0"));
        assert!(is_in("Meshes/chair.glb#Texture0", "Meshes/chair.glb") && !is_in("Meshes/chair.glb2#Texture0", "Meshes/chair.glb"));
        // Deleting the model lists the material as using it.
        let root = std::env::temp_dir().join(format!("nos_packed_texture_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Materials")).unwrap();
        std::fs::create_dir_all(root.join("Meshes")).unwrap();
        std::fs::write(root.join("Meshes/chair.glb"), b"").unwrap();
        std::fs::write(root.join(file), &material).unwrap();
        assert_eq!(referencers_on_disk(&root, "Meshes/chair.glb", &not), [(file.to_owned(), 1)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An instance names its parent and its values' textures: it follows them renamed or
    /// moved, and is listed as using its parent when that's deleted.
    #[test]
    fn an_instance_follows_its_parent() {
        use nos_engine::material::{MaterialAsset, MaterialValue};
        let mut instance = MaterialAsset::instance_of("Materials/Neon.material.ron");
        instance.values.insert("Picture".into(), MaterialValue::Texture("Textures/sign.png".into()));
        let (file, not) = ("Materials/Neon Red.material.ron", NotPaths::default());
        let text = instance.to_text();
        assert_eq!(uses_in(file, &text, "Materials/Neon.material.ron", &not), 1);
        let renamed = retarget(file, &text, "Materials/Neon.material.ron", "Materials/Tube.material.ron", &not);
        assert_eq!(MaterialAsset::from_text(&renamed).unwrap().parent.as_deref(), Some("Materials/Tube.material.ron"));
        let moved = retarget(file, &text, "Textures", "Pictures", &not);
        assert_eq!(MaterialAsset::from_text(&moved).unwrap().values["Picture"], MaterialValue::Texture("Pictures/sign.png".into()));
        let root = std::env::temp_dir().join(format!("nos_instance_parent_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Materials")).unwrap();
        std::fs::write(root.join("Materials/Neon.material.ron"), MaterialAsset::default().to_text()).unwrap();
        std::fs::write(root.join(file), &text).unwrap();
        assert_eq!(referencers_on_disk(&root, "Materials/Neon.material.ron", &not), [(file.to_owned(), 1)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn counts_and_retargets_each_way_of_writing() {
        let level = r#"a: "Meshes/sofa.glb", b: "Meshes/sofa.glb2", c: "Sounds/Doors/Open", d: "Sounds/Doors""#;
        let file = "levels/A.level.ron";
        let not = NotPaths::default();
        assert_eq!(uses_in(file, level, "Meshes/sofa.glb", &not), 1);
        assert_eq!(uses_in(file, level, "Sounds/Doors", &not), 2, "the folder and inside it");
        assert_eq!(uses_in(file, level, "Sounds/Door", &not), 0);
        let replaced = retarget(file, level, "Meshes/sofa.glb", "Meshes/bed.glb", &not);
        assert!(replaced.starts_with(r#"a: "Meshes/bed.glb", b: "Meshes/sofa.glb2""#));

        // A .gltf names the files beside it.
        let gltf = r#"{"images":[{"uri":"plaster.png"},{"uri":"old%20wood.png"}],"buffers":[{"uri":"bed.bin"}]}"#;
        let file = "texture_test/10/bed.gltf";
        assert_eq!(uses_in(file, gltf, "texture_test/10/plaster.png", &not), 1);
        assert_eq!(uses_in(file, gltf, "texture_test/10/old wood.png", &not), 1);
        assert_eq!(uses_in(file, gltf, "texture_test/plaster.png", &not), 0);
        assert_eq!(uses_in(file, gltf, "texture_test/10", &not), 0, "can't name its own folder");
        let replaced = retarget(file, gltf, "texture_test/10/plaster.png", "Textures/wood.png", &not);
        assert!(replaced.contains(r#""uri":"../../Textures/wood.png""#), "{replaced}");
        // Written with %20, moved to a name without a space, and back.
        let replaced = retarget(file, gltf, "texture_test/10/old wood.png", "texture_test/10/oak.png", &not);
        assert!(replaced.contains(r#""uri":"oak.png""#), "{replaced}");
        assert_eq!(uses_in(file, &replaced, "texture_test/10/old wood.png", &not), 0);
        let back = retarget(file, &replaced, "texture_test/10/oak.png", "texture_test/10/old oak.png", &not);
        assert!(back.contains(r#""uri":"old oak.png""#), "{back}");
        // A .gltf can't be pointed at its own folder.
        assert_eq!(retarget(file, gltf, "texture_test/10/bed.bin", "texture_test/10", &not), gltf);
    }

    #[test]
    fn replace_references_in_the_open_level() {
        let mut world = World::new();
        let sound = |path: &str| {
            let source = SoundSource::ambient(path);
            (LevelObject(ObjectKind::Sound(source.clone())), source, Transform::default())
        };
        let used = world.spawn(sound("Sounds/a.wav")).id();
        let other = world.spawn(sound("Sounds/ab.wav")).id();
        let steps = world.spawn((LevelObject(ObjectKind::Empty), Transform::default(), Footsteps("Sounds/a.wav".into()))).id();

        assert_eq!(retarget_open_level(&mut world, "Sounds/a.wav", "Sounds/b.wav"), 2);
        assert_eq!(world.get::<SoundSource>(used).unwrap().sound, "Sounds/b.wav");
        assert_eq!(world.get::<SoundSource>(other).unwrap().sound, "Sounds/ab.wav");
        assert_eq!(world.get::<Footsteps>(steps).unwrap().0, "Sounds/b.wav");
    }

    #[test]
    fn a_tv_follows_its_renamed_camera() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<nos_engine::render::NosMaterial>();
        let world = app.world_mut();
        let camera = |name: &str| LevelObjectData::new(name, Transform::default(), ObjectKind::Camera(default()));
        let tv = |camera: &str| ObjectKind::Tv { video: None, camera: Some(camera.into()) };
        let hall = spawn_object(world, &camera("Hall Camera"));
        let monitor = spawn_object(world, &LevelObjectData::new("TV", Transform::default(), tv("Hall Camera")));
        let other = spawn_object(world, &LevelObjectData::new("TV 2", Transform::default(), tv("Stairs Camera")));
        rename_object(world, hall, "Storage Camera");
        assert_eq!(world.get::<Name>(hall).unwrap().as_str(), "Storage Camera");
        assert_eq!(world.get::<LevelObject>(monitor).unwrap().0, tv("Storage Camera"));
        assert_eq!(world.get::<LevelObject>(other).unwrap().0, tv("Stairs Camera"), "another camera's TV");
        assert_eq!(follow_rename(world, "Storage Camera", "Storage Camera"), 0, "the same name");
    }

    /// A game's component naming another object.
    #[derive(Component, Reflect, Default, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Beam {
        lights: Option<Entity>,
    }

    /// A game component on an object's light naming an object by its name, as the level
    /// was read: once that object is renamed, the light's component names it by its new
    /// name, saved so and still holding it.
    #[test]
    fn a_components_game_component_follows_its_renamed_object() {
        use nos_engine::game_state::GameStateAppExt;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .register_game_component::<Beam>();
        let world = app.world_mut();
        let mut lamp = LevelObjectData::new("Lamp", Transform::default(), ObjectKind::Empty);
        lamp.add_component("Point Light");
        lamp.components[0].game_components.insert("Beam".into(), r#"(lights: Some("Hatch"))"#.into());
        let hatch = spawn_object(world, &LevelObjectData::new("Hatch", Transform::default(), ObjectKind::Empty));
        let lamp = spawn_object(world, &lamp);
        let light = nos_engine::level::components::component_entities(world, lamp)[0];
        assert_eq!(world.get::<Beam>(light).unwrap().lights, Some(hatch), "found as the level opens");

        rename_object(world, hatch, "Trapdoor");
        let saved = nos_engine::level::level_objects(world).into_iter().find(|object| object.name == "Lamp").unwrap();
        let saved = &saved.components[0].game_components["Beam"];
        assert!(saved.contains(r#"Some("Trapdoor")"#), "{saved}");
        assert_eq!(world.get::<Beam>(light).unwrap().lights, Some(hatch), "still the same object");
    }

    #[derive(Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Item {
        name: String,
        picture: String,
        sounds: Vec<String>,
        goes_with: Vec<DataRef<Item>>,
    }
    impl GameData for Item {
        fn fields(f: &mut Fields) {
            f.field("picture").asset(AssetKind::Texture);
            f.field("sounds").asset(AssetKind::Sound);
        }
    }

    #[derive(Component, Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Door {
        /// Another object of the level.
        twin: ObjectRef,
        item: DataRef<Item>,
        creak: String,
    }
    impl Actor for Door {}

    #[test]
    fn a_folder_called_as_a_kind_or_a_field_renames_only_paths() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_data::<Item>().add_actor::<Door>();
        let not = NotPaths::of(app.world());
        let file = "Item/Key.data.ron";
        // Written by hand: comments, a raw text, a list, a field the game no longer has.
        let data = r##"(
    // The "Item" of the hall, "Item/Key.data.ron". /* "Item" */
    kind: "Item", /* /* "Item" */ "Item" */
    fields: {
        "name": "Item",
        "picture": "Item/key.png", "Item" : "Item/old.png",
        "sounds": [ "Item", r"Item/a.wav", r#"Item/b.wav"# ],
        "goes_with": ["Item/Tape.data.ron", "Items/Other.data.ron"],
        "a \"Item": '"', "gone": ('\'', 'é','"', "picture/b.png"),
    },
)"##;
        assert!(DataAsset::from_text(data).is_ok());
        assert_eq!(uses_in(file, data, "Item", &not), 6, "not the kind, a name, a field or a comment");
        let expected = data
            .replace(r#""Item/key.png", "Item" : "Item/old.png""#, r#""Things/key.png", "Item" : "Things/old.png""#)
            .replace(r##"[ "Item", r"Item/a.wav", r#"Item/b.wav"# ]"##, r##"[ "Things", r"Things/a.wav", r#"Things/b.wav"# ]"##)
            .replace(r#"["Item/Tape"#, r#"["Things/Tape"#);
        assert_eq!(retarget(file, data, "Item", "Things", &not), expected);
        // A folder called as a field: the field keeps its name.
        let moved = retarget(file, data, "picture", "Pictures", &not);
        assert_eq!(moved, data.replace("\"picture/b.png", "\"Pictures/b.png"));
        assert_eq!(DataAsset::from_text(&moved).unwrap().fields.len(), 7);
        // A kind the game doesn't have: its fields may all be paths, its kind isn't.
        let gone = r#"(fields: {"map": "Map", "Map": 1}, kind: "Map")"#;
        assert_eq!(retarget("a.data.ron", gone, "Map", "Maps", &not), r#"(fields: {"map": "Maps", "Map": 1}, kind: "Map")"#);
        // What isn't right is read on through, or left.
        for broken in [r#"(kind: "Item", fields: {"picture": "Item/a"#, "(((", "))\"", "r#\"Item", "/* \"", "'", "'\\", ":,é"] {
            retarget(file, broken, "Item", "Things", &not);
        }
    }

    #[test]
    fn a_folder_called_as_a_class_or_an_object_renames_only_paths() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_data::<Item>().add_actor::<Door>();
        let not = NotPaths::of(app.world());
        let mut actor = ActorData::new("Door");
        for (field, value) in [("twin", r#""Door""#), ("item", r#""Door/Key.data.ron""#), ("creak", r#""Door""#)] {
            actor.set(field, value).unwrap();
        }
        let mut door = LevelObjectData::new("Door", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor).in_folder("Door");
        door.tags = vec!["Door".into()];
        door.footsteps = "Door".into();
        let tv = ObjectKind::Tv { video: Some("Door/film.mp4".into()), camera: Some("Door".into()) };
        let mut tv = LevelObjectData::new("TV", Transform::IDENTITY, tv);
        let mut level = Level::empty("Door");
        level.objects = vec![door.clone(), tv.clone()];
        // As it is after the folder "Door" became "Doors".
        door.footsteps = "Doors".into();
        let fields = &mut door.actor.as_mut().unwrap().fields;
        fields.insert("item".into(), ron::Value::String("Doors/Key.data.ron".into()));
        fields.insert("creak".into(), ron::Value::String("Doors".into()));
        if let ObjectKind::Tv { video, .. } = &mut tv.kind {
            *video = Some("Doors/film.mp4".into());
        }

        // In its file.
        let text = ron::ser::to_string_pretty(&level, default()).unwrap();
        assert_eq!(uses_in("a.level.ron", &text, "Door", &not), 4);
        let read: Level = ron::from_str(&retarget("a.level.ron", &text, "Door", "Doors", &not)).unwrap();
        assert_eq!((read.name.as_str(), &read.objects), ("Door", &vec![door.clone(), tv.clone()]));

        // Open in the editor, both ways it's corrected.
        for moved in [true, false] {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
                .init_asset::<Image>()
                .init_asset::<Mesh>()
                .init_asset::<nos_engine::render::NosMaterial>()
                .add_data::<Item>()
                .add_actor::<Door>();
            let placed: Vec<Entity> = level.objects.iter().map(|data| spawn_object(app.world_mut(), data)).collect();
            if moved {
                crate::content::follow_move(app.world_mut(), "Door", "Doors");
            } else {
                assert_eq!(retarget_open_level(app.world_mut(), "Door", "Doors"), 2);
            }
            let now = |at: usize| object_data(app.world().entity(placed[at])).unwrap();
            assert_eq!((now(0), now(1)), (door.clone(), tv.clone()));
        }
    }

    /// A class and a kind of data with a field called `kind`, a data asset or a file.
    #[derive(Component, Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Lamp {
        kind: DataRef<LampKind>,
        class: DataRef<LampKind>,
    }
    impl Actor for Lamp {}

    #[derive(Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct LampKind {
        kind: DataRef<LampKind>,
        fields: Vec<DataRef<LampKind>>,
    }
    impl GameData for LampKind {}

    #[derive(Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Bulb {
        kind: String,
        name: String,
    }
    impl GameData for Bulb {
        fn fields(f: &mut Fields) {
            f.field("kind").asset(AssetKind::Texture);
        }
    }

    #[test]
    fn fields_called_as_the_files_own_words_follow_too() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_data::<LampKind>().add_data::<Bulb>().add_actor::<Lamp>();
        let not = NotPaths::of(app.world());
        let follows = |file: &str, text: &str, uses: usize| {
            assert_eq!(uses_in(file, text, "Lamps", &not), uses, "{text}");
            let moved = retarget(file, text, "Lamps", "Lights", &not);
            assert_eq!(moved.matches("\"Lights/").count(), uses, "{moved}");
            assert_eq!(retarget(file, &moved, "Lights", "Lamps", &not), text);
            moved
        };
        // A level: a data asset, and in a class the game no longer has a file.
        let mut level = Level::empty("Lamps");
        for class in ["Lamp", "Gone"] {
            let mut actor = ActorData::new(class);
            actor.set("kind", r#""Lamps/Oil.data.ron""#).unwrap();
            actor.set("class", r#""Lamps/Gas.data.ron""#).unwrap();
            level.objects.push(LevelObjectData::new("Lamps", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor));
        }
        follows("a.level.ron", &ron::ser::to_string_pretty(&level, default()).unwrap(), 4);
        // Data files: the kind itself stays, also written last and called as the folder.
        follows("a.data.ron", r#"(kind: "LampKind", fields: {"kind": "Lamps/Oil.data.ron", "fields": ["Lamps/Gas.data.ron"]})"#, 2);
        follows("a.data.ron", r#"(kind: "Bulb", fields: {"kind": "Lamps/glass.png", "name": "Lamps"})"#, 1);
        let moved = follows("a.data.ron", r#"(fields: {"kind": "Lamps/Oil.data.ron"}, kind: "Lamps")"#, 1);
        assert!(moved.ends_with(r#"kind: "Lamps")"#), "{moved}");
    }

    /// Reads as anything, every text of it `TEXT`: each field there is, also those
    /// a file leaves out, lists with one thing in them, and of each enum the
    /// variant `pick` (counted round; `most` is how many the largest has).
    #[derive(Clone, Copy)]
    struct Filled<'a> {
        pick: usize,
        most: &'a std::cell::Cell<usize>,
    }

    const TEXT: &str = "Folder";
    type NotFilled = serde::de::value::Error;

    impl<'de> serde::Deserializer<'de> for Filled<'_> {
        type Error = NotFilled;

        fn deserialize_any<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
            v.visit_borrowed_str(TEXT)
        }
        fn deserialize_bool<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
            v.visit_bool(true)
        }
        fn deserialize_f32<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
            v.visit_f32(0.5)
        }
        fn deserialize_f64<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
            v.visit_f64(0.5)
        }
        serde::forward_to_deserialize_any! { char str string bytes byte_buf identifier ignored_any }
        whole_numbers! { deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64 }

        fn deserialize_option<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
            v.visit_some(self)
        }
        fn deserialize_unit<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
            v.visit_unit()
        }
        fn deserialize_unit_struct<V: serde::de::Visitor<'de>>(self, _: &'static str, v: V) -> Result<V::Value, NotFilled> {
            v.visit_unit()
        }
        fn deserialize_newtype_struct<V: serde::de::Visitor<'de>>(self, _: &'static str, v: V) -> Result<V::Value, NotFilled> {
            v.visit_newtype_struct(self)
        }
        fn deserialize_seq<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
            self.deserialize_tuple(1, v)
        }
        fn deserialize_tuple<V: serde::de::Visitor<'de>>(self, length: usize, v: V) -> Result<V::Value, NotFilled> {
            v.visit_seq(serde::de::value::SeqDeserializer::new(std::iter::repeat_n(self, length)))
        }
        fn deserialize_tuple_struct<V: serde::de::Visitor<'de>>(self, _: &'static str, length: usize, v: V) -> Result<V::Value, NotFilled> {
            self.deserialize_tuple(length, v)
        }
        fn deserialize_map<V: serde::de::Visitor<'de>>(self, v: V) -> Result<V::Value, NotFilled> {
            v.visit_map(serde::de::value::MapDeserializer::new(std::iter::once((TEXT, self))))
        }
        fn deserialize_struct<V: serde::de::Visitor<'de>>(self, _: &'static str, fields: &'static [&'static str], v: V) -> Result<V::Value, NotFilled> {
            v.visit_map(serde::de::value::MapDeserializer::new(fields.iter().map(|field| (*field, self))))
        }
        fn deserialize_enum<V: serde::de::Visitor<'de>>(self, _: &'static str, variants: &'static [&'static str], v: V) -> Result<V::Value, NotFilled> {
            self.most.set(self.most.get().max(variants.len()));
            v.visit_enum(FilledVariant(variants[self.pick % variants.len()], self))
        }
    }

    impl<'de> serde::de::IntoDeserializer<'de> for Filled<'_> {
        type Deserializer = Self;
        fn into_deserializer(self) -> Self {
            self
        }
    }

    struct FilledVariant<'a>(&'static str, Filled<'a>);

    impl<'de, 'a> serde::de::EnumAccess<'de> for FilledVariant<'a> {
        type Error = NotFilled;
        type Variant = Filled<'a>;
        fn variant_seed<S: serde::de::DeserializeSeed<'de>>(self, seed: S) -> Result<(S::Value, Filled<'a>), NotFilled> {
            Ok((seed.deserialize(serde::de::value::StrDeserializer::new(self.0))?, self.1))
        }
    }

    impl<'de> serde::de::VariantAccess<'de> for Filled<'_> {
        type Error = NotFilled;
        fn unit_variant(self) -> Result<(), NotFilled> {
            Ok(())
        }
        fn newtype_variant_seed<S: serde::de::DeserializeSeed<'de>>(self, seed: S) -> Result<S::Value, NotFilled> {
            seed.deserialize(self)
        }
        fn tuple_variant<V: serde::de::Visitor<'de>>(self, length: usize, v: V) -> Result<V::Value, NotFilled> {
            serde::Deserializer::deserialize_tuple(self, length, v)
        }
        fn struct_variant<V: serde::de::Visitor<'de>>(self, fields: &'static [&'static str], v: V) -> Result<V::Value, NotFilled> {
            serde::Deserializer::deserialize_struct(self, "", fields, v)
        }
    }

    /// Fails when a level gets a new text that only one of the two ways of
    /// correcting knows: add a name to `NAMES`, a path to `asset_paths_mut`.
    #[test]
    fn a_levels_file_and_the_open_level_take_the_same_texts_for_paths() {
        let most = std::cell::Cell::new(1);
        let (mut pick, mut kinds, mut paths, mut all) = (0, BTreeSet::new(), 0, String::new());
        while pick < most.get() {
            let mut level: Level = serde::Deserialize::deserialize(Filled { pick, most: &most }).unwrap();
            // An older level's Level Settings sun, ambient light, fog and picture are
            // read, never written: they become objects as it loads (`Level::from_ron`).
            let _ = level.environment.old_world_light();
            let _ = level.environment.old_picture();
            // An older object's Solid off too: it's the No Collision filter as it loads.
            level.objects.iter_mut().for_each(|object| object.no_collision = false);
            let text = ron::ser::to_string_pretty(&level, default()).unwrap();
            // All there is is in the file.
            assert_eq!(format!("{:?}", ron::from_str::<Level>(&text).unwrap()), format!("{level:?}"));
            let moved = retarget("a.level.ron", &text, TEXT, "Things", &default());
            let mut uses = 0;
            for object in &mut level.objects {
                kinds.insert(format!("{:?}", object.kind).split([' ', '(']).next().unwrap().to_owned());
                for path in object.asset_paths_mut() {
                    assert_eq!(path, TEXT);
                    *path = "Things".into();
                    uses += 1;
                }
            }
            assert_eq!(format!("{:?}", ron::from_str::<Level>(&moved).unwrap()), format!("{level:?}"));
            assert_eq!(uses_in("a.level.ron", &text, TEXT, &default()), uses);
            paths = paths.max(uses);
            pick += 1;
            all += &text;
        }
        // Also what a file leaves out when it's empty, and each name known as none.
        for name in NAMES.iter().chain(&["mask", "hit_sound", "shader", "video", "fields"]) {
            assert!(all.contains(&format!("{name}: ")), "{name}");
        }
        assert!(kinds.len() >= 15 && paths >= 8, "{kinds:?}, {paths} paths");
    }

    #[test]
    fn class_defaults_are_found() {
        let class = "Pickup".to_owned();
        let defaults = vec![
            ("icon".to_owned(), ron::Value::String("Textures/pickup.png".into())),
            ("on".to_owned(), ron::Value::Bool(true)),
            ("sounds".to_owned(), ron::Value::Seq(vec![ron::Value::String("Sounds/Beep".into())])),
        ];
        let classes = || [(&class, defaults.as_slice())];
        let found = class_defaults_using(classes(), "Textures/pickup.png", &default());
        assert_eq!(found, [Referencer::ClassDefault { class: class.clone(), field: "icon".into() }]);
        assert!(!found[0].can_replace());
        assert_eq!(class_defaults_using(classes(), "Sounds", &default()).len(), 1, "inside a list, in a folder");
        assert!(class_defaults_using(classes(), "Textures/other.png", &default()).is_empty());
        let plain = BTreeMap::from([(class.clone(), BTreeSet::from(["icon".to_owned()]))]);
        assert!(class_defaults_using(classes(), "Textures", &plain).is_empty(), "a field that's no path");
    }
}
