//! Which of a game's assets an export takes: only those it uses, as Unreal's cook
//! takes only the packages its maps reference (and what those reference), with the
//! directories it's told to always cook (Project Settings > Packaging: Additional
//! Asset Directories to Cook, Directories to Always Package).
//!
//! What's used, starting from:
//! - the levels exported, with their navigation meshes and lightmaps;
//! - `project.ron`: the texts in quotes of its settings (the game's icon among them);
//! - every data asset (`.data.ron`), which game code finds by its name or kind at run
//!   time (`data.get`, `data.all`), as Unreal's Asset Manager cooks every primary
//!   asset it's told to scan for, and every data table (`.table.ron`) and curve
//!   (`.curve.ron`), found by their names too (`tables.row`, `curves.value`);
//! - the texts the game's classes and kinds of data hold by default, written in
//!   their code ([`super::class_defaults`]; Unreal: what a class's default object
//!   references);
//! - Project Settings > Export > Always Export ([`super::ProjectExport::always_export`]):
//!   files and folders game code opens by a path of its own, which reading files
//!   can't find;
//!
//! then whatever each of those names, and so on: a `.ron` file (a level, prefab,
//! material, data asset, sequence, Animation States, import settings) by any text in
//! quotes that's a file's path in `assets/`, or a folder's (a folder of sounds: the
//! files in it), but in fields never a path ([`crate::asset_names::NOT_PATHS`]: an
//! object's name, the Scene's folders, tags); a shader (`.wgsl`) by the files it
//! `#import`s; a glTF model (`.gltf`, `.glb`) by its buffers' and pictures' paths,
//! from its own folder. Each file goes with its import settings (`.import.ron`), and
//! the [`CREDITS_FILE`] of its folder and those above it goes with it too. Paths are
//! matched in any case, as Windows opens them. A level not exported stays out even
//! when something names it (Project Settings > Export > Levels to Export decides).
//!
//! What's left out is listed with why ([`LeftOut`]), and paths named that aren't in
//! `assets/` ([`NotFound`]), so a missing asset can be traced.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
};

use crate::{
    actor::{DATA_EXTENSION, TABLE_EXTENSION},
    curve::CURVE_EXTENSION,
    asset_names::{may_be_path, quoted, Quoted},
    import::{files_a_model_names, MODEL_EXTENSIONS, SETTINGS_ENDING, TEXTURE_EXTENSIONS},
    level::LEVEL_EXTENSION,
    lightmap::level_of_lightmap_file,
    nav::saved::level_of_navigation_file,
    project::PROJECT_FILE,
    sound::SOUND_EXTENSIONS,
};

/// The file that credits what its folder (and those in it) holds, where it came from
/// and its licence: it goes with any of them.
pub const CREDITS_FILE: &str = "CREDITS.md";

/// What names a path that's in neither the game's assets nor a folder there,
/// noted when it ends as a file of the game's would, besides pictures, models and sounds.
const OTHER_ENDINGS: [&str; 12] = ["ron", "wgsl", "bin", "ttf", "otf", "mp4", "mkv", "webm", "mov", "avi", "mpg", "mpeg"];

/// Said of a file Project Settings > Export > Always Export names.
pub const ALWAYS_EXPORT: &str = "Project Settings > Export > Always Export";

/// A file of the game's assets an export leaves out, and why, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// Its path in `assets/`.
    pub place: String,
    pub why: String,
    /// For a level not exported, what exported names it (a level's file, `project.ron`...):
    /// game code loading it there (`world.load_level`) won't find it. Empty for others.
    pub named_by: Vec<String>,
}

/// A path something exported names that's no file or folder of the game's assets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotFound {
    /// The path, as from `assets/`.
    pub name: String,
    /// What names it: a file's path in `assets/`, `project.ron`, "a class's default"
    /// or [`ALWAYS_EXPORT`].
    pub by: String,
}

/// What an export takes of the game's assets.
pub(crate) struct AssetsUsed {
    /// Those taken, as places in the list given, in its order.
    pub taken: Vec<usize>,
    pub left_out: Vec<LeftOut>,
    pub not_found: Vec<NotFound>,
}

/// Where following what's used starts, besides the levels and data assets.
pub(crate) struct Roots<'a> {
    /// Whether the level at this path in `assets/` is exported.
    pub is_exported_level: &'a dyn Fn(&str) -> bool,
    /// The project's `project.ron`, as written.
    pub project_text: &'a str,
    /// What the game's classes hold by default.
    pub class_defaults: &'a [String],
    /// Project Settings > Export > Always Export.
    pub always: &'a [String],
}

/// Which of `files` (each file of the game's assets with its path there, `/` between
/// folders) an export takes, starting from `roots`; what it leaves out and why; and
/// what's named but not there.
pub(crate) fn assets_used(files: &[(PathBuf, String)], roots: &Roots) -> AssetsUsed {
    let mut finder = Finder::new(files, roots.is_exported_level);
    for (i, (_, place)) in files.iter().enumerate() {
        let exported = match level_of_side_file(place) {
            Some(level) => (roots.is_exported_level)(&level),
            None => is_level(place) && (roots.is_exported_level)(place),
        };
        let found_by_name = [DATA_EXTENSION, TABLE_EXTENSION, CURVE_EXTENSION].iter().any(|ending| lower(place).ends_with(&format!(".{ending}")));
        if exported || found_by_name {
            finder.take(i, "");
        }
    }
    for one in quoted(roots.project_text).into_iter().filter(|one| !one.is_name) {
        finder.name(&one.says, "", PROJECT_FILE);
    }
    for text in roots.class_defaults {
        finder.name(text, "", "a class's default");
    }
    for entry in roots.always {
        finder.always(entry);
    }
    while let Some(i) = finder.to_read.pop() {
        finder.read(i);
    }
    finder.credits();
    finder.finish()
}

/// Lower case, as paths are matched (Windows opens them in any case).
fn lower(path: &str) -> String {
    path.to_lowercase()
}

fn is_level(place: &str) -> bool {
    lower(place).ends_with(&format!(".{LEVEL_EXTENSION}"))
}

/// The folder `place` is in ("" for `assets/` itself).
fn folder_of(place: &str) -> &str {
    place.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The level a navigation mesh or lightmaps file is of, as a path in `assets/`.
fn level_of_side_file(place: &str) -> Option<String> {
    let (folder, name) = place.rsplit_once('/').unwrap_or(("", place));
    let level = level_of_navigation_file(name).or_else(|| level_of_lightmap_file(name))?;
    Some(if folder.is_empty() { level } else { format!("{folder}/{level}") })
}

/// `text` as a path in `assets/`, written from `folder` ("" for `assets/` itself):
/// `\` as `/`, `.` and `..` gone. None for what can't be one (empty, a drive's or
/// a web address, above `assets/`, a line break).
fn clean(text: &str, folder: &str) -> Option<String> {
    let text = text.trim().replace('\\', "/");
    if text.is_empty() || text.len() > 1024 || text.starts_with('/') || text.contains(':') || text.chars().any(char::is_control) {
        return None;
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether `path` ends as a file of the game's would.
fn is_file_like(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some((_, ending)) = name.rsplit_once('.') else { return false };
    let ending = ending.to_ascii_lowercase();
    let endings = TEXTURE_EXTENSIONS.iter().chain(&MODEL_EXTENSIONS).chain(&SOUND_EXTENSIONS).chain(&OTHER_ENDINGS);
    endings.into_iter().any(|e| *e == ending)
}

struct Finder<'a> {
    files: &'a [(PathBuf, String)],
    /// Each file by its path, in lower case.
    by_place: HashMap<String, usize>,
    /// The files in each folder (not in those inside it), by its path in lower case.
    in_folder: HashMap<String, Vec<usize>>,
    is_exported_level: &'a dyn Fn(&str) -> bool,
    taken: Vec<bool>,
    to_read: Vec<usize>,
    /// Levels not exported that something exported names, with what names them.
    named_levels: BTreeMap<usize, Vec<String>>,
    not_found: Vec<NotFound>,
}

impl<'a> Finder<'a> {
    fn new(files: &'a [(PathBuf, String)], is_exported_level: &'a dyn Fn(&str) -> bool) -> Self {
        let mut by_place = HashMap::new();
        let mut in_folder: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, (_, place)) in files.iter().enumerate() {
            by_place.entry(lower(place)).or_insert(i);
            in_folder.entry(lower(folder_of(place))).or_default().push(i);
        }
        let taken = vec![false; files.len()];
        Self { files, by_place, in_folder, is_exported_level, taken, to_read: Vec::new(), named_levels: BTreeMap::new(), not_found: Vec::new() }
    }

    /// File `i` goes in, with its import settings, and is read for what it names; a
    /// level that isn't exported only noted as named by `by`.
    fn take(&mut self, i: usize, by: &str) {
        if self.taken[i] {
            return;
        }
        let place = &self.files[i].1;
        if is_level(place) && !(self.is_exported_level)(place) {
            let named = self.named_levels.entry(i).or_default();
            if !by.is_empty() && !named.iter().any(|b| b == by) {
                named.push(by.to_owned());
            }
            return;
        }
        self.taken[i] = true;
        self.to_read.push(i);
        if let Some(&settings) = self.by_place.get(&lower(&format!("{place}{SETTINGS_ENDING}"))) {
            self.take(settings, "");
        }
    }

    /// What `text`, written from `folder` in the file `by`, names goes in: the file
    /// of that path, or the files in the folder of that path (`#` and what follows,
    /// a part inside a model's file, left out where the whole isn't one); noted if
    /// it ends as a file would but is neither.
    fn name(&mut self, text: &str, folder: &str, by: &str) {
        let whole = clean(text, folder);
        let without_part = text.split_once('#').and_then(|(file, _)| clean(file, folder));
        for path in whole.iter().chain(&without_part) {
            let key = lower(path);
            if let Some(&i) = self.by_place.get(&key) {
                return self.take(i, by);
            }
            if let Some(files) = self.in_folder.get(&key).cloned() {
                return files.into_iter().for_each(|i| self.take(i, by));
            }
        }
        let Some(path) = without_part.or(whole).filter(|path| is_file_like(path)) else { return };
        if !self.not_found.iter().any(|seen| lower(&seen.name) == lower(&path)) {
            self.not_found.push(NotFound { name: path, by: by.to_owned() });
        }
    }

    /// An entry of Always Export goes in: the file, or everything in the folder and
    /// those inside it; noted if it's neither.
    fn always(&mut self, entry: &str) {
        let Some(path) = clean(entry, "") else { return };
        let key = lower(&path);
        if let Some(&i) = self.by_place.get(&key) {
            return self.take(i, ALWAYS_EXPORT);
        }
        let inside = format!("{key}/");
        let found: Vec<usize> = (0..self.files.len()).filter(|&i| lower(&self.files[i].1).starts_with(&inside)).collect();
        if found.is_empty() {
            self.not_found.push(NotFound { name: path, by: ALWAYS_EXPORT.into() });
        }
        found.into_iter().for_each(|i| self.take(i, ALWAYS_EXPORT));
    }

    /// What file `i` names goes in. One that can't be read names nothing (it's still
    /// copied as it is).
    fn read(&mut self, i: usize) {
        let (file, place) = &self.files[i];
        let name = lower(place);
        if name.ends_with(".ron") {
            let Ok(text) = std::fs::read_to_string(file) else { return };
            // A data table's CSV is the editor's, for Reimport: the game never reads it.
            let table = name.ends_with(&format!(".{TABLE_EXTENSION}"));
            let is_source = |one: &Quoted| table && one.place.last().is_some_and(|(_, field)| field == "source") && !one.place.iter().any(|(_, field)| field == "rows");
            for one in quoted(&text).into_iter().filter(|one| may_be_path(one) && !is_source(one)) {
                self.name(&one.says, "", place);
            }
        } else if name.ends_with(".wgsl") {
            // `#import "Shaders/common.wgsl"::tint`: a path from `assets/`, as Bevy's shader
            // loader reads it (the path as written, never from the shader's folder).
            let Ok(text) = std::fs::read_to_string(file) else { return };
            for one in quoted(&text) {
                self.name(&one.says, "", place);
            }
        } else if MODEL_EXTENSIONS.iter().any(|ending| name.ends_with(&format!(".{ending}"))) {
            let Ok(bytes) = std::fs::read(file) else { return };
            for uri in files_a_model_names(place, &bytes).unwrap_or_default() {
                self.name(&uri, folder_of(place), place);
            }
        }
    }

    /// The credits of each folder anything taken is in, and of those above it.
    fn credits(&mut self) {
        let mut folders: Vec<String> = Vec::new();
        for ((_, place), _) in self.files.iter().zip(&self.taken).filter(|(_, taken)| **taken) {
            let mut folder = folder_of(place);
            loop {
                if !folders.iter().any(|f| f == folder) {
                    folders.push(folder.to_owned());
                }
                if folder.is_empty() {
                    break;
                }
                folder = folder_of(folder);
            }
        }
        for folder in folders {
            let credits = if folder.is_empty() { CREDITS_FILE.to_owned() } else { format!("{folder}/{CREDITS_FILE}") };
            if let Some(&i) = self.by_place.get(&lower(&credits)) {
                self.taken[i] = true;
            }
        }
    }

    fn finish(self) -> AssetsUsed {
        let mut left_out = Vec::new();
        for (i, (_, place)) in self.files.iter().enumerate().filter(|(i, _)| !self.taken[*i]) {
            let named_by = self.named_levels.get(&i).cloned().unwrap_or_default();
            let why = if is_level(place) {
                let mut why = "not in Project Settings > Export > Levels to Export".to_owned();
                if !named_by.is_empty() {
                    why += &format!(", though {} names it", named_by.join(", "));
                }
                why
            } else if let Some(level) = level_of_side_file(place) {
                format!("its level, {level}, isn't exported")
            } else {
                "nothing exported names it".to_owned()
            };
            left_out.push(LeftOut { place: place.clone(), why, named_by });
        }
        let taken = (0..self.files.len()).filter(|&i| self.taken[i]).collect();
        AssetsUsed { taken, left_out, not_found: self.not_found }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_cleaned_from_their_folder() {
        assert_eq!(clean(" Textures\\a.png ", "").as_deref(), Some("Textures/a.png"));
        assert_eq!(clean("../Shared/./wood.png", "Meshes/Kitchen").as_deref(), Some("Meshes/Shared/wood.png"));
        assert_eq!(clean("bed.bin", "texture_test/5").as_deref(), Some("texture_test/5/bed.bin"));
        for none in ["", "  ", "../a.png", "/a.png", "C:/a.png", "data:application/octet-stream;base64,AAAA", "a\nb", "."] {
            assert_eq!(clean(none, ""), None, "{none:?}");
        }
        assert!(is_file_like("Sounds/gone.WAV") && is_file_like("a/b.material.ron") && !is_file_like("walks at 1.5 m/s"));
        assert!(!is_file_like("Sounds/Doors") && !is_file_like("c.rgb"));
        assert_eq!(level_of_side_file("levels/Hall.navmesh").as_deref(), Some("levels/Hall.level.ron"));
        assert_eq!(level_of_side_file("Hall.lightmaps").as_deref(), Some("Hall.level.ron"));
        assert_eq!(level_of_side_file("levels/Hall.level.ron"), None);
    }
}
