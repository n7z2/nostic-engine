//! Import: files from anywhere on the computer copied into the project's `assets/`,
//! with the Import button in Assets, Import Here... on a folder, or dropped onto the
//! window. (Unreal: Import, and dropping files on the Content Browser.)
//!
//! - The original is only read. The copy is written whole beside its place and then put
//!   there, so nothing ever sees half a file and a failed import changes nothing.
//! - A name that's taken is asked about: Keep Both, Replace, Leave It Out. Replacing
//!   keeps the asset's import settings and all that uses it.
//! - What the engine can't read isn't copied: it's said what to make of it instead.
//! - A spreadsheet's `.csv` becomes a data table, asked about first (`table_import`).
//! - A `.gltf` comes with the files it's made of, in a folder of its own.
//! - Where each came from is remembered for Reimport, in `.editor/`: a path on this
//!   person's computer means nothing to another, so it isn't in the project's files.
//!
//! Also here: what's said when a file was read again ([`FileReimported`]).

use std::{
    collections::{BTreeMap, HashSet},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Mutex},
};

use bevy::{
    prelude::*,
    tasks::{block_on, poll_once, IoTaskPool, Task},
    window::PrimaryWindow,
};
use bevy_egui::{egui, EguiContexts};
use nos_engine::{
    import::{
        files_of_gltf,
        reimport::{reimport, FileReimported, Reimported, Reimports},
        settings_file, ImportSettings,
    },
    level::write_safely,
};
use serde::{Deserialize, Serialize};

use crate::{
    content::{after_move, check_name, copy_name, file_name, is_fixed, join, kind_of, parent, split_ending, ContentKind},
    details::is_playing,
    references::is_in,
    theme::icons,
    thumbs::Thumbnails,
    toast::{ToastId, ToastKind},
    ui::{assets_root, editor_dir, EditorState},
};

pub fn build(app: &mut App) {
    app.insert_resource(ImportedFrom::load(editor_dir().join("ImportedFrom.ron")))
        .add_systems(Update, (take_dropped_files, take_chosen_files, finish_checks, finish_copies, say_reimported).chain());
}

// ---------------------------------------------------------------------------
// What goes where
// ---------------------------------------------------------------------------

/// A file to be imported, with those it's made of.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    /// The chosen file.
    from: PathBuf,
    /// Where it goes, a path in `assets/`.
    to: String,
    /// A `.gltf`'s other files, as paths from its folder.
    with: Vec<String>,
}

impl Item {
    /// Each file and where it goes, the chosen one last: the others are there when it is.
    fn files(&self, root: &Path) -> Vec<(PathBuf, String)> {
        let folder = self.from.parent().unwrap_or(Path::new(""));
        let with = self.with.iter().map(|file| (folder.join(file), as_spelled(root, &join(parent(&self.to), file))));
        with.chain([(self.from.clone(), self.to.clone())]).collect()
    }

    /// Something is there already, if only the import settings of an asset that's gone:
    /// they'd count for this one.
    fn is_taken(&self, root: &Path) -> bool {
        self.replaces(root) || self.files(root).iter().any(|(_, to)| settings_file(&root.join(to)).exists())
    }

    /// One of its files is there already.
    fn replaces(&self, root: &Path) -> bool {
        self.files(root).iter().any(|(_, to)| root.join(to).exists())
    }

    /// The same under a name that's free, as a copy's: a `.gltf`'s folder has it.
    fn under_free_name(&self, root: &Path, used: &HashSet<String>) -> Self {
        let free = |to: String| Self { to, ..self.clone() };
        if !is_gltf(&self.from) {
            // (A settings file left behind by a deleted asset isn't for this one.)
            let taken = |path: &str| root.join(path).exists() || settings_file(&root.join(path)).exists() || used.contains(&path.to_lowercase());
            return free(copy_name(&self.to, taken));
        }
        let taken = |folder: &str| root.join(folder).exists() || used.iter().any(|path| is_in(path, &folder.to_lowercase()));
        free(join(&copy_name(parent(&self.to), taken), file_name(&self.to)))
    }
}

/// A path in `root` as it's spelled on the disk, as far as it's there: to Windows
/// `sofa.glb` and `Sofa.glb` are one file, but levels name assets to the letter.
fn as_spelled(root: &Path, path: &str) -> String {
    path.split('/').fold(String::new(), |folder, part| {
        let there = root.join(&folder);
        let mut name = part.to_owned();
        if there.join(part).exists() {
            let names = std::fs::read_dir(&there).into_iter().flatten().flatten();
            let names: Vec<String> = names.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
            if !names.iter().any(|name| name == part) {
                name = names.into_iter().find(|name| name.to_lowercase() == part.to_lowercase()).unwrap_or(name);
            }
        }
        join(&folder, &name)
    })
}

fn is_gltf(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("gltf"))
}

/// What the engine makes of a file called `name`: nothing if it can be imported, else
/// why not and what to do instead.
fn why_not(name: &str) -> Result<(), String> {
    if matches!(kind_of(name), ContentKind::Model | ContentKind::Sound | ContentKind::Video | ContentKind::Image | ContentKind::Shader) {
        return Ok(());
    }
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending).to_ascii_lowercase();
    Err(match ending.as_str() {
        "blend" | "blend1" => "export it from Blender as a .glb (File > Export > glTF 2.0; the settings are in docs/blender_guide.md)".into(),
        "fbx" | "obj" | "dae" | "stl" | "ply" | "3ds" | "x3d" | "abc" | "usd" | "usda" | "usdc" | "usdz" | "max" | "ma" | "mb" => {
            "open or import it in Blender and export it as a .glb (docs/blender_guide.md)".into()
        }
        "psd" | "xcf" | "kra" | "tif" | "tiff" | "gif" | "webp" | "exr" | "hdr" | "svg" | "dds" | "avif" | "heic" => "save it as a .png".into(),
        "m4a" | "aac" | "wma" | "aif" | "aiff" | "opus" | "mid" | "midi" => "save it as an .ogg or a .wav".into(),
        "ron" => "levels, prefabs and data files are made in the editor; one of another project is copied into its folder with the computer's own file window".into(),
        "" => "it has no ending that says what it is".into(),
        other => format!("the engine doesn't read .{other} files"),
    })
}

/// `name` without what a name in Assets can't have.
pub(crate) fn clean_name(name: &str) -> String {
    let allowed = |c: char| if check_name(&format!("a{c}a")).is_ok() { c } else { '_' };
    let (stem, ending) = split_ending(name);
    let stem: String = stem.chars().map(allowed).collect();
    let stem = stem.trim().trim_matches('.').trim();
    format!("{}{ending}", if stem.is_empty() { "Imported" } else { stem })
}

/// Where `files` go in `folder`, and for those that can't, why not.
fn plan(root: &Path, files: &[PathBuf], folder: &str) -> (Vec<Item>, Vec<String>) {
    let (mut items, mut refused) = (Vec::<Item>::new(), Vec::new());
    for from in files {
        let name = from.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let item = (|| {
            if from.is_dir() {
                return Err("a folder isn't imported: choose the files in it".into());
            }
            why_not(&name)?;
            let name = clean_name(&name);
            if !is_gltf(from) {
                return Ok(Item { from: from.clone(), to: as_spelled(root, &join(folder, &name)), with: Vec::new() });
            }
            let with = files_of_gltf(from).map_err(|why| format!("{why}. Export it as a .glb, which has everything inside"))?;
            if let Some(missing) = with.iter().find(|file| !from.with_file_name(file).is_file()) {
                return Err(format!("{missing}, which it uses, isn't beside it. Export it as a .glb, which has everything inside"));
            }
            Ok(Item { from: from.clone(), to: as_spelled(root, &join(&join(folder, split_ending(&name).0), &name)), with })
        })();
        match item {
            Err(why) => refused.push(format!("{name}: {why}")),
            Ok(item) if same_file(from, &root.join(&item.to)) => refused.push(format!("{name}: it's this very file")),
            Ok(item) if items.iter().any(|other| other.from == item.from) => {}
            Ok(item) => items.push(item),
        }
    }
    (items, refused)
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// What to do with those whose name is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    KeepBoth,
    Replace,
    LeaveOut,
}

/// The items as they're to be copied. Two of one name in one go never replace each
/// other, nor what's still being copied (`used`, in lowercase).
fn settle(root: &Path, items: Vec<Item>, taken: Taken, mut used: HashSet<String>) -> Vec<Item> {
    let mut settled = Vec::new();
    for item in items {
        let is_used = item.files(root).iter().any(|(_, to)| used.contains(&to.to_lowercase()));
        let item = match (is_used, item.is_taken(root), taken) {
            (false, false, _) | (false, true, Taken::Replace) => item,
            (_, true, Taken::LeaveOut) => continue,
            _ => item.under_free_name(root, &used),
        };
        used.extend(item.files(root).iter().map(|(_, to)| to.to_lowercase()));
        settled.push(item);
    }
    settled
}

// ---------------------------------------------------------------------------
// Copying
// ---------------------------------------------------------------------------

/// Copies an item's files into `root`: all of them beside their places first, then put
/// there. An error leaves what was there.
fn copy_in(root: &Path, item: &Item) -> Result<(), String> {
    let files = item.files(root);
    let mut written: Vec<(PathBuf, PathBuf)> = Vec::new();
    let copied = files.iter().try_for_each(|(from, to)| {
        let target = root.join(to);
        if same_file(from, &target) {
            return Ok(());
        }
        let said = |error: std::io::Error| format!("{}: {error}", from.display());
        let folder = target.parent().unwrap_or(root);
        std::fs::create_dir_all(folder).map_err(said)?;
        // Hidden in Assets, and no asset's name.
        let name = target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let part = folder.join(format!(".importing-{}-{name}", std::process::id()));
        written.push((part.clone(), target));
        // Not `fs::copy`: that takes a read-only mark along too.
        let copy = || {
            let mut file = std::fs::File::create(&part)?;
            std::io::copy(&mut std::fs::File::open(from)?, &mut file)?;
            file.flush()
        };
        copy().map_err(said)
    });
    let put = copied.and_then(|()| put_in_place(&written));
    for (part, _) in &written {
        let _ = std::fs::remove_file(part); // (gone already where it was put in its place)
    }
    put
}

/// Puts each written file (the first of two) in its place, all of them or none. One
/// alone takes the old one's place in one go; of several, the old ones are kept beside
/// theirs until all the new are there.
fn put_in_place(written: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let said = |target: &Path, error: std::io::Error| format!("Can't write {}: {error}", target.display());
    if let [(part, target)] = written {
        return std::fs::rename(part, target).map_err(|error| said(target, error));
    }
    // Where the old one of each is meanwhile, if there was one.
    let mut placed: Vec<(&Path, Option<PathBuf>)> = Vec::new();
    for (part, target) in written {
        let name = target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let aside = target.with_file_name(format!(".replaced-{}-{name}", std::process::id()));
        let put = || {
            let old = target.exists().then_some(aside);
            if let Some(old) = &old {
                std::fs::rename(target, old)?;
            }
            placed.push((target, old));
            std::fs::rename(part, target)
        };
        let Err(error) = put() else { continue };
        let mut why = said(target, error);
        for (target, old) in placed.iter().rev() {
            match old {
                Some(old) => {
                    if let Err(error) = std::fs::rename(old, target) {
                        why += &format!("\nThe old {} is now {}: {error}", target.display(), old.display());
                    }
                }
                None => drop(std::fs::remove_file(target)),
            }
        }
        return Err(why);
    }
    for old in placed.iter().filter_map(|(_, old)| old.as_ref()) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// A number for what's in an asset's file and those it's made of, to see whether it's
/// still as it was imported (FNV-1a; the same on every computer and version).
fn print_of(file: &Path) -> Option<String> {
    let mut files = vec![file.to_owned()];
    if is_gltf(file) {
        files.extend(files_of_gltf(file).ok()?.iter().map(|with| file.with_file_name(with)));
    }
    let mut print = 0xcbf2_9ce4_8422_2325_u64;
    let mut part = vec![0; 1 << 16];
    for file in files {
        let mut file = std::fs::File::open(file).ok()?;
        loop {
            let read = file.read(&mut part).ok()?;
            if read == 0 {
                break;
            }
            print = part[..read].iter().fold(print, |print, byte| (print ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
        }
    }
    Some(format!("{print:016x}"))
}

// ---------------------------------------------------------------------------
// Where they came from
// ---------------------------------------------------------------------------

/// Where an asset was imported from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Origin {
    /// The file on this computer.
    from: PathBuf,
    /// [`print_of`] the asset as it was imported.
    print: String,
}

/// Where the assets came from on this person's computer.
#[derive(Resource, Debug, Default)]
pub struct ImportedFrom {
    origins: BTreeMap<String, Origin>,
    file: PathBuf,
}

impl ImportedFrom {
    /// As `file` keeps it (none yet if it isn't there).
    pub(crate) fn load(file: PathBuf) -> Self {
        let origins = match std::fs::read_to_string(&file) {
            Ok(text) => ron::from_str(&text).unwrap_or_else(|why| {
                warn!("{} can't be read, so where assets were imported from isn't known: {why}", file.display());
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        Self { origins, file }
    }

    /// The file the asset `path` was imported from.
    pub fn of(&self, path: &str) -> Option<&Path> {
        self.origins.get(path).map(|origin| origin.from.as_path())
    }

    fn change(&mut self, change: impl FnOnce(&mut BTreeMap<String, Origin>)) {
        let before = self.origins.clone();
        change(&mut self.origins);
        if self.origins == before {
            return;
        }
        let saved = ron::ser::to_string_pretty(&self.origins, default()).map_err(|e| e.to_string()).and_then(|text| {
            let _ = std::fs::create_dir_all(self.file.parent().unwrap_or(Path::new("")));
            write_safely(&self.file, &text)
        });
        if let Err(why) = saved {
            warn!("Can't keep where assets were imported from: {why}");
        }
    }
}

/// Notes the asset `path` as imported from the file `from` on this computer, for
/// Reimport (none: forgets where it was from). For one made from a file kept where it is,
/// such as a data table's CSV from outside `assets/`.
pub(crate) fn remember_origin(world: &mut World, path: &str, from: Option<&Path>) {
    let Some(mut origins) = world.get_resource_mut::<ImportedFrom>() else { return };
    let origin = from.map(|from| Origin { from: std::path::absolute(from).unwrap_or_else(|_| from.to_owned()), print: print_of(from).unwrap_or_default() });
    origins.change(|all| match origin {
        Some(origin) => drop(all.insert(path.to_owned(), origin)),
        None => drop(all.remove(path)),
    });
}

/// After `from` was moved or renamed to `to` in Assets (a file or a folder); `files`:
/// the asset files that moved, as they were called.
pub fn follow_move(world: &mut World, from: &str, to: &str, files: &[String]) {
    if let Some(mut origins) = world.get_resource_mut::<ImportedFrom>() {
        origins.change(|all| {
            *all = std::mem::take(all).into_iter().map(|(path, origin)| (after_move(&path, from, to).unwrap_or(path), origin)).collect();
        });
    }
    are_gone(world, files);
    note_for_copies(world, from, Some(to));
}

/// What's being copied goes where its asset was taken meanwhile, or nowhere if that was
/// deleted ([`finish_copies`]).
fn note_for_copies(world: &mut World, from: &str, to: Option<&str>) {
    let Some(mut state) = world.get_resource_mut::<EditorState>() else { return };
    for copy in &mut state.importing.copies {
        copy.moved.push((from.to_owned(), to.map(str::to_owned)));
    }
}

/// After `path` was deleted in Assets, with these asset files.
pub fn follow_delete(world: &mut World, path: &str, files: &[String]) {
    if let Some(mut origins) = world.get_resource_mut::<ImportedFrom>() {
        origins.change(|all| all.retain(|one, _| !is_in(one, path)));
    }
    are_gone(world, files);
    note_for_copies(world, path, None);
}

/// After `copy` was made of `path` in Assets.
pub fn follow_copy(world: &mut World, path: &str, copy: &str) {
    if let Some(mut origins) = world.get_resource_mut::<ImportedFrom>() {
        origins.change(|all| {
            if let Some(origin) = all.get(path).cloned() {
                all.insert(copy.to_owned(), origin);
            }
        });
    }
}

/// The editor itself took these files from where they were.
fn are_gone(world: &mut World, files: &[String]) {
    for file in files {
        if let Some(mut reimports) = world.get_resource_mut::<Reimports>() {
            reimports.is_gone(file);
        }
        Thumbnails::forget(world, file);
    }
}

// ---------------------------------------------------------------------------
// Importing
// ---------------------------------------------------------------------------

/// Imports going on.
#[derive(Default)]
pub struct Importing {
    /// Files being held over the window.
    over: bool,
    /// Files dropped, until no more come.
    dropped: Vec<PathBuf>,
    /// The computer's window for choosing files is open, for this folder.
    choosing: Option<(String, Mutex<mpsc::Receiver<Vec<PathBuf>>>)>,
    /// Asked one after the other.
    questions: Vec<Question>,
    checks: Vec<Checking>,
    copies: Vec<Copying>,
    /// Changed files that were read again, said together once no more come.
    read_again: Vec<String>,
    quiet_for: f32,
    /// Read again for a setting changed in its tab, which shows it: not said.
    pub(crate) for_settings: HashSet<String>,
    /// CSVs being imported as data tables, asked about one after the other.
    pub(crate) tables: crate::table_import::CsvImports,
}

/// What's asked about files whose name is taken.
struct Question {
    items: Vec<Item>,
    /// Reimport: the asset isn't as it was imported any more.
    reimport: bool,
}

/// Files being copied, on another thread.
struct Copying {
    task: Task<Vec<(Item, Result<Option<String>, String>)>>,
    items: Vec<Item>,
    root: PathBuf,
    toast: ToastId,
    reimport: bool,
    /// What was moved (to where) or deleted in Assets since it began.
    moved: Vec<(String, Option<String>)>,
}

/// A copy that's done.
struct Copied {
    items: Vec<(Item, Result<Option<String>, String>)>,
    root: PathBuf,
    toast: ToastId,
    reimport: bool,
    moved: Vec<(String, Option<String>)>,
}

/// Where the asset `path` is after all that was `moved`; nothing if it was deleted.
fn where_now(path: &str, moved: &[(String, Option<String>)]) -> Option<String> {
    moved.iter().try_fold(path.to_owned(), |path, (from, to)| match to {
        Some(to) => Some(after_move(&path, from, to).unwrap_or(path)),
        None => (!is_in(&path, from)).then_some(path),
    })
}

/// Takes what was copied to where `item` was along to its asset's place now, or away if
/// that was deleted.
fn bring_along(root: &Path, item: &Item, moved: &[(String, Option<String>)]) -> Result<(), String> {
    let landed = item.files(root).into_iter().map(|(_, at)| root.join(at));
    // Its folder, if that was moved or deleted itself, was made again for it.
    let folder = parent(&item.to);
    let tidy = || if where_now(folder, moved).as_deref() != Some(folder) {
        let _ = std::fs::remove_dir(root.join(folder)); // (leaves one that isn't empty)
    };
    let Some(to) = where_now(&item.to, moved) else {
        landed.for_each(|file| drop(std::fs::remove_file(file)));
        tidy();
        return Ok(());
    };
    // (It landed before it was moved: it went along already.)
    let places = Item { to, ..item.clone() }.files(root).into_iter().map(|(_, at)| root.join(at));
    let files: Vec<(PathBuf, PathBuf)> = landed.zip(places).filter(|(from, to)| from != to && from.exists()).collect();
    for (_, to) in &files {
        std::fs::create_dir_all(to.parent().unwrap_or(root)).map_err(|error| format!("{}: {error}", to.display()))?;
    }
    if !files.is_empty() {
        put_in_place(&files)?;
        tidy();
    }
    Ok(())
}

/// Reimport: whether an asset and the file it was imported from have changed, looked at
/// on another thread.
struct Checking {
    path: String,
    root: PathBuf,
    origin: Origin,
    /// [`print_of`] the asset and the file.
    task: Task<[Option<String>; 2]>,
}

impl Importing {
    /// A window of it is open, so the Asset Tray stays up.
    pub fn has_window(&self) -> bool {
        !self.questions.is_empty() || self.tables.has_window()
    }

    /// What's being copied now, in lowercase.
    fn used(&self) -> HashSet<String> {
        self.copies.iter().flat_map(|copy| copy.items.iter().flat_map(|item| item.files(&copy.root))).map(|(_, to)| to.to_lowercase()).collect()
    }
}

/// Why nothing can be imported into `folder` now.
fn why_not_into(folder: &str, playing: bool) -> Option<&'static str> {
    if playing {
        return Some("Stop playing first");
    }
    is_fixed(folder).then_some("Levels and C++ classes have folders of their own: open another one to import into")
}

/// Imports `files` into `folder` of Assets; asks first about names that are taken.
pub fn import_files(world: &mut World, files: &[PathBuf], folder: &str) {
    import_into(world, &assets_root(), files, folder);
}

pub(crate) fn import_into(world: &mut World, root: &Path, files: &[PathBuf], folder: &str) {
    let why_not = why_not_into(folder, is_playing(world));
    if let Some(why_not) = why_not {
        world.resource_mut::<EditorState>().toasts.fail(why_not);
        return;
    }
    // A spreadsheet's CSV becomes a data table, its rows' kind asked first.
    let (tables, files): (Vec<PathBuf>, Vec<PathBuf>) = files.iter().cloned().partition(|file| crate::table_import::is_csv(file) && !file.is_dir());
    crate::table_import::ask(world, &tables, folder);
    let state = &mut *world.resource_mut::<EditorState>();
    let (items, refused) = plan(root, &files, folder);
    if !refused.is_empty() {
        let text = if refused.len() == 1 { "Not imported".to_owned() } else { format!("{} files not imported", refused.len()) };
        state.toasts.push(ToastKind::Fail, text, refused.join("\n"));
    }
    if items.is_empty() {
        return;
    }
    // One question for all of them, also for what's dropped while it's open.
    if let Some(question) = state.importing.questions.iter_mut().find(|question| !question.reimport) {
        question.items.extend(items);
    } else if items.iter().any(|item| item.is_taken(root)) {
        state.importing.questions.push(Question { items, reimport: false });
    } else {
        begin(world, root, items, Taken::KeepBoth, false);
    }
}

/// Copies the items on another thread ([`finish_copies`] then shows them).
fn begin(world: &mut World, root: &Path, mut items: Vec<Item>, taken: Taken, reimport: bool) {
    if reimport {
        // Renamed or deleted since it was asked for: not made again where it was.
        let is_there = |item: &Item| world.get_resource::<ImportedFrom>().is_none_or(|origins| origins.of(&item.to) == Some(&item.from));
        let gone: Vec<String> = items.extract_if(.., |item| !is_there(item)).map(|item| item.to).collect();
        for path in gone {
            world.resource_mut::<EditorState>().toasts.fail(format!("{path} isn't there any more"));
        }
    }
    let state = &mut *world.resource_mut::<EditorState>();
    let used = state.importing.used();
    if reimport {
        // It's being copied in already: not a second one beside it.
        items.retain(|item| !used.contains(&item.to.to_lowercase()));
    }
    let items = settle(root, items, taken, used);
    let Some(first) = items.first() else { return };
    let doing = if reimport { "Reimporting" } else { "Importing" };
    let toast = state.toasts.pending(match items.len() {
        1 => format!("{doing} {}", file_name(&first.to)),
        many => format!("{doing} {many} files"),
    });
    let (root, copies) = (root.to_owned(), items.clone());
    let into = root.clone();
    let task = IoTaskPool::get().spawn(async move {
        let copy = |item: Item| {
            let copied = copy_in(&into, &item).map(|()| print_of(&into.join(&item.to)));
            (item, copied)
        };
        copies.into_iter().map(copy).collect()
    });
    state.importing.copies.push(Copying { task, items, root, toast, reimport, moved: Vec::new() });
}

/// What was copied is remembered, read again where it's used, and shown in Assets.
fn finish_copies(world: &mut World) {
    let Some(mut state) = world.get_resource_mut::<EditorState>().filter(|state| !state.importing.copies.is_empty()) else { return };
    let mut done = Vec::new();
    state.importing.copies.retain_mut(|copy| match block_on(poll_once(&mut copy.task)) {
        Some(items) => {
            let (root, moved) = (std::mem::take(&mut copy.root), std::mem::take(&mut copy.moved));
            done.push(Copied { items, root, toast: copy.toast, reimport: copy.reimport, moved });
            false
        }
        None => true,
    });
    for Copied { items, root, toast, reimport: again, moved } in done {
        let (mut there, mut failed) = (Vec::new(), Vec::new());
        for (mut item, mut result) in items {
            let now = where_now(&item.to, &moved);
            if now.as_ref() != Some(&item.to) {
                result = result.and_then(|print| bring_along(&root, &item, &moved).map(|()| print));
                let Some(now) = now else {
                    failed.push(format!("{} was deleted meanwhile", item.to));
                    continue;
                };
                item.to = now;
            }
            match result {
                Ok(print) => {
                    if let (Some(print), Some(mut origins)) = (print, world.get_resource_mut::<ImportedFrom>()) {
                        let origin = Origin { from: item.from.clone(), print };
                        origins.change(|all| drop(all.insert(item.to.clone(), origin)));
                    }
                    for (_, file) in item.files(&root) {
                        read_again(world, &file);
                    }
                    there.push(item.to);
                }
                Err(why) => failed.push(why),
            }
        }
        let state = &mut *world.resource_mut::<EditorState>();
        state.content.look_again();
        if let (Some(first), false) = (there.first(), again) {
            state.content.reveal(first);
        }
        let did = if again { "Reimported" } else { "Imported" };
        let text = match &there[..] {
            [] => format!("Nothing {}", did.to_lowercase()),
            [one] => format!("{did} {one}"),
            more => format!("{did} {} files", more.len()),
        };
        let kind = if failed.is_empty() { ToastKind::Success } else { ToastKind::Fail };
        state.toasts.finish(toast, kind, text, failed.join("\n"));
    }
}

/// Has what uses the asset file `path` read it again, its picture in Assets too. Gives
/// whether something uses it.
pub fn read_again(world: &mut World, path: &str) -> bool {
    Thumbnails::forget(world, path);
    if ImportSettings::usual(path).is_none() {
        // A shader: Bevy's watcher doesn't see one put in place of another. (A `.gltf`'s
        // data and videos aren't assets of Bevy's: nothing happens.)
        if let Some(server) = world.get_resource::<AssetServer>() {
            server.reload(path.to_owned());
        }
        return false;
    }
    world.contains_resource::<Reimports>() && reimport(world, path)
}

/// Reimport: the file the asset `path` was imported from is copied in again, if it's
/// there and has changed; else the one in Assets is only read again. Asks first where the
/// one in Assets was changed itself since.
pub fn reimport_asset(world: &mut World, path: &str) {
    if kind_of(path) == ContentKind::DataTable {
        // From the CSV it keeps, in its tab, to be saved there.
        return crate::table_tab::reimport(world, path);
    }
    reimport_in(world, &assets_root(), path);
}

fn reimport_in(world: &mut World, root: &Path, path: &str) {
    let asset = root.join(path);
    let origin = world.get_resource::<ImportedFrom>().and_then(|origins| origins.origins.get(path)).cloned();
    let Some(origin) = origin.filter(|origin| !same_file(&origin.from, &asset)) else {
        read_for_person(world, root, path, String::new());
        return;
    };
    let importing = &mut world.resource_mut::<EditorState>().importing;
    if importing.checks.iter().any(|check| check.path == path) || importing.used().contains(&path.to_lowercase()) {
        return; // it's being looked at, or copied
    }
    let from = origin.from.clone();
    let task = IoTaskPool::get().spawn(async move { [print_of(&asset), print_of(&from)] });
    importing.checks.push(Checking { path: path.to_owned(), root: root.to_owned(), origin, task });
}

/// What was looked at for Reimport is copied, asked about or read.
fn finish_checks(world: &mut World) {
    let Some(mut state) = world.get_resource_mut::<EditorState>().filter(|state| !state.importing.checks.is_empty()) else { return };
    let mut done = Vec::new();
    for mut check in std::mem::take(&mut state.importing.checks) {
        match block_on(poll_once(&mut check.task)) {
            Some(prints) => done.push((check, prints)),
            None => state.importing.checks.push(check),
        }
    }
    for (Checking { path, root, origin, .. }, [now, there]) in done {
        let path = path.as_str();
        let from = origin.from.display();
        let about;
        if there.is_none() {
            about = format!("From Assets: {from}, which it was imported from, can't be read");
        } else if there == now {
            about = format!("{from} hasn't changed");
        } else {
            let (mut items, refused) = plan(&root, std::slice::from_ref(&origin.from), parent(path));
            let state = &mut *world.resource_mut::<EditorState>();
            let Some(item) = items.pop() else {
                state.toasts.push(ToastKind::Fail, format!("Couldn't reimport {path}"), refused.join("\n"));
                continue;
            };
            let item = Item { to: path.to_owned(), ..item }; // it may have been renamed since
            if now.is_some_and(|now| now != origin.print) {
                if !state.importing.questions.iter().any(|question| question.reimport && question.items.contains(&item)) {
                    state.importing.questions.push(Question { items: vec![item], reimport: true });
                }
            } else {
                begin(world, &root, vec![item], Taken::Replace, true);
            }
            continue;
        }
        read_for_person(world, &root, path, about);
    }
}

/// The asset as it is now, read again as it was asked to be; `about`: what else there is
/// to say.
fn read_for_person(world: &mut World, root: &Path, path: &str, mut about: String) {
    if !root.join(path).is_file() {
        world.resource_mut::<EditorState>().toasts.fail(format!("{path} isn't there any more"));
        return;
    }
    let used = read_again(world, path);
    if !used {
        // (Else it's said when it has been read: `say_reimported`.)
        let when = match ImportSettings::usual(path) {
            Some(_) => "Nothing uses it now: it's read when something does",
            None => "It's read anew each time it starts",
        };
        about = [about.as_str(), when].join("\n").trim().to_owned();
    }
    if !used || !about.is_empty() {
        world.resource_mut::<EditorState>().toasts.push(ToastKind::Info, format!("Reading {path} again"), about);
    }
}

// ---------------------------------------------------------------------------
// Choosing and dropping files
// ---------------------------------------------------------------------------

/// Opens the computer's own window for choosing files to import into `folder`. Never in
/// a test or a run nobody is at.
pub fn choose_files(world: &mut World, folder: &str) {
    let playing = is_playing(world);
    let state = &mut *world.resource_mut::<EditorState>();
    if let Some(why_not) = why_not_into(folder, playing) {
        state.toasts.fail(why_not);
        return;
    }
    if state.importing.choosing.is_some() {
        state.toasts.info("The window for choosing files is open already");
        return;
    }
    if cfg!(test) || nos_engine::settings::is_unattended() {
        return;
    }
    #[cfg(windows)]
    {
        // In front of the editor, which waits for it.
        let editor = world.query_filtered::<&RawHandleWrapper, With<PrimaryWindow>>().single(world).ok().cloned();
        let (send, chosen) = mpsc::channel();
        // On a thread of its own, so the editor goes on behind it.
        std::thread::spawn(move || {
            use nos_engine::{import, sound::SOUND_EXTENSIONS};
            let all: Vec<&str> = [&import::MODEL_EXTENSIONS[..], &import::TEXTURE_EXTENSIONS, &SOUND_EXTENSIONS, &VIDEO_EXTENSIONS, &["wgsl", "csv"]].concat();
            let mut window = rfd::FileDialog::new();
            if let Some(editor) = &editor {
                // SAFETY: on Windows a window can belong to one of another thread, and
                // `editor` keeps that one until this is closed.
                window = window.set_parent(&unsafe { editor.get_handle() });
            }
            let files = window
                .set_title("Import")
                .add_filter("Everything that can be imported", &all)
                .add_filter("Models", &import::MODEL_EXTENSIONS)
                .add_filter("Textures", &import::TEXTURE_EXTENSIONS)
                .add_filter("Sounds", &SOUND_EXTENSIONS)
                .add_filter("Videos", &VIDEO_EXTENSIONS)
                .add_filter("Data tables (CSV)", &["csv"])
                .add_filter("All files", &["*"])
                .pick_files();
            let _ = send.send(files.unwrap_or_default());
        });
        world.resource_mut::<EditorState>().importing.choosing = Some((folder.to_owned(), Mutex::new(chosen)));
    }
    #[cfg(not(windows))]
    state.toasts.info("Drop the files onto the editor's window to import them");
}

#[cfg(windows)]
use {crate::content::VIDEO_EXTENSIONS, bevy::window::RawHandleWrapper};

fn take_chosen_files(world: &mut World) {
    let Some(mut state) = world.get_resource_mut::<EditorState>() else { return };
    let Some((_, chosen)) = &state.importing.choosing else { return };
    let files = match chosen.lock().map(|chosen| chosen.try_recv()) {
        Ok(Err(mpsc::TryRecvError::Empty)) => return,
        Ok(Ok(files)) => files,
        _ => Vec::new(),
    };
    let folder = state.importing.choosing.take().map(|(folder, _)| folder).unwrap_or_default();
    if !files.is_empty() {
        import_files(world, &files, &folder);
    }
}

/// Files dropped onto the editor's window go into the folder that's open in Assets. They
/// come one by one, and are imported together.
fn take_dropped_files(world: &mut World, mut events: Local<bevy::ecs::event::EventCursor<FileDragAndDrop>>) {
    let window = world.query_filtered::<Entity, With<PrimaryWindow>>().single(world).ok();
    let Some(all) = world.get_resource::<Events<FileDragAndDrop>>() else { return };
    let new: Vec<FileDragAndDrop> = events.read(all).cloned().collect();
    let Some(mut state) = world.get_resource_mut::<EditorState>() else { return };
    let (mut dropped, mut elsewhere) = (false, false);
    for event in new {
        match event {
            FileDragAndDrop::HoveredFile { window: at, .. } if Some(at) == window => state.importing.over = true,
            FileDragAndDrop::HoveredFileCanceled { .. } => state.importing.over = false,
            FileDragAndDrop::DroppedFile { window: at, path_buf } if Some(at) == window => {
                state.importing.over = false;
                state.importing.dropped.push(path_buf);
                dropped = true;
            }
            // The window the game plays in.
            FileDragAndDrop::DroppedFile { .. } => elsewhere = true,
            _ => {}
        }
    }
    if elsewhere {
        state.toasts.info("Drop files onto the editor's own window to import them");
    }
    if dropped || state.importing.dropped.is_empty() {
        return;
    }
    let files = std::mem::take(&mut state.importing.dropped);
    let folder = state.content.open_folder().to_owned();
    import_files(world, &files, &folder);
}

// ---------------------------------------------------------------------------
// Said and asked
// ---------------------------------------------------------------------------

/// Seconds without another file read again before they're said together.
const TOGETHER: f32 = 0.6;

/// Toasts for files that were read again, and their new pictures.
fn say_reimported(world: &mut World, mut events: Local<bevy::ecs::event::EventCursor<FileReimported>>) {
    let Some(all) = world.get_resource::<Events<FileReimported>>() else { return };
    let new: Vec<FileReimported> = events.read(all).cloned().collect();
    for FileReimported { path, outcome, asked } in new {
        if outcome == Reimported::Read {
            Thumbnails::forget(world, &path);
        }
        let Some(mut state) = world.get_resource_mut::<EditorState>() else { return };
        let state = &mut *state;
        let for_settings = asked && state.importing.for_settings.remove(&path);
        match outcome {
            Reimported::Read if for_settings => {}
            Reimported::Read => {
                state.importing.read_again.push(path);
                state.importing.quiet_for = 0.0;
            }
            Reimported::AfterStop => {
                state.toasts.push(ToastKind::Info, format!("{} will be read again after Stop", file_name(&path)), "It's in the level that plays");
            }
            Reimported::Failed(why) => {
                state.toasts.push(ToastKind::Fail, format!("{path} can't be read, so the one from before stays"), why);
            }
            Reimported::Deleted => {
                state.toasts.push(ToastKind::Fail, format!("{path} was deleted"), "What's in the level keeps it until the level is opened again");
                state.content.look_again();
            }
        }
    }
    let passed = world.get_resource::<Time<Real>>().map_or(0.0, Time::delta_secs);
    let Some(mut state) = world.get_resource_mut::<EditorState>().filter(|state| !state.importing.read_again.is_empty()) else { return };
    state.importing.quiet_for += passed;
    if state.importing.quiet_for < TOGETHER {
        return;
    }
    let mut files = std::mem::take(&mut state.importing.read_again);
    files.sort();
    files.dedup();
    match &files[..] {
        [one] => state.toasts.success(format!("{one} was read again")),
        more => state.toasts.push(ToastKind::Success, format!("{} files were read again", more.len()), named(more)),
    };
}

/// The first few of `files` by name.
fn named(files: &[String]) -> String {
    const NAMED: usize = 5;
    let names: Vec<&str> = files.iter().take(NAMED).map(|file| file_name(file)).collect();
    let more = files.len().saturating_sub(NAMED);
    names.join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() }
}

/// The question about names that are taken, and where held files would go.
pub fn ui_import(world: &mut World) {
    let Some(ctx) = world.run_system_cached(|mut contexts: EguiContexts| contexts.try_ctx_mut().cloned()).ok().flatten() else { return };
    show(&ctx, world, &assets_root());
}

fn show(ctx: &egui::Context, world: &mut World, root: &Path) {
    crate::table_import::dialog(ctx, world, root);
    let playing = is_playing(world);
    let mut state = world.resource_mut::<EditorState>();
    if state.importing.over {
        let folder = state.content.open_folder();
        let (icon, text) = match why_not_into(folder, playing) {
            Some(why_not) => (icons::WARNING, why_not.to_owned()),
            None => (icons::DOWNLOAD_SIMPLE, format!("Import into {}", join("Assets", folder).trim_end_matches('/'))),
        };
        egui::Area::new(egui::Id::new("import_drop")).order(egui::Order::Tooltip).interactable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(16).show(ui, |ui| ui.label(egui::RichText::new(format!("{icon}  {text}")).size(16.0)));
        });
    }
    let Some(question) = state.importing.questions.first() else { return };
    let Some(answer) = question_window(ctx, question, root) else { return };
    let question = state.importing.questions.remove(0);
    match answer {
        Answer::Cancel => {}
        Answer::ReadAssets => {
            for item in &question.items {
                read_again(world, &item.to);
            }
        }
        Answer::Import(_) if playing && !question.reimport => drop(state.toasts.fail("Stop playing first")),
        Answer::Import(taken) => begin(world, root, question.items, taken, question.reimport),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Import(Taken),
    /// Reimport: the asset as it is now, read again.
    ReadAssets,
    Cancel,
}

fn question_window(ctx: &egui::Context, question: &Question, root: &Path) -> Option<Answer> {
    let taken: Vec<&Item> = question.items.iter().filter(|item| item.is_taken(root)).collect();
    let one = taken.len() == 1;
    // Assets that are gone, their import settings left behind.
    let gone: Vec<&Item> = taken.iter().copied().filter(|item| !item.replaces(root)).collect();
    let (mut open, mut answer) = (true, None);
    egui::Window::new(if question.reimport { "Reimport" } else { "Import" })
        // Over the Asset Tray too.
        .order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(440.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.label(match (question.reimport, one) {
                (true, _) => "This asset was changed in Assets since it was imported. Reimporting puts the file it came from in its place, and the changes are lost.".to_owned(),
                (false, true) if !gone.is_empty() => "The import settings of an asset with this name that's gone are still there:".to_owned(),
                (false, true) => "There's an asset with this name already:".to_owned(),
                (false, false) => format!("There are assets with these {} names already:", taken.len()),
            });
            egui::ScrollArea::vertical().id_salt("taken").max_height(150.0).show(ui, |ui| {
                for item in &taken {
                    ui.label(egui::RichText::new(format!("{}  {}", kind_of(&item.to).icon(), item.to)).strong());
                    ui.weak(format!("from {}", item.from.display()));
                    if !one && gone.contains(item) {
                        ui.weak("It's gone, but its import settings are still there");
                    }
                }
            });
            let free = question.items.len() - taken.len();
            if free > 0 {
                ui.weak(format!("{free} more with names that are free {} imported too.", if free == 1 { "is" } else { "are" }));
            }
            if !question.reimport && !gone.is_empty() {
                ui.weak("Keep Both: the new one is read as usual, under the next free name. Replace: those settings count for it.");
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let mut button = |text: &str, hint: &str, then: Answer| {
                    if ui.button(text).on_hover_text(hint).clicked() {
                        answer = Some(then);
                    }
                };
                if question.reimport {
                    button("Replace", "The file it was imported from, as it is now", Answer::Import(Taken::Replace));
                    button("Keep This One", "It's only read again as it is in Assets", Answer::ReadAssets);
                } else {
                    button("Keep Both", "The new one gets the next free name, as a duplicate", Answer::Import(Taken::KeepBoth));
                    button("Replace", "The new one takes its place everywhere it's used, with its import settings. Not undone by Undo", Answer::Import(Taken::Replace));
                    if question.items.len() > 1 {
                        button(if one { "Leave It Out" } else { "Leave Them Out" }, "Only the others are imported", Answer::Import(Taken::LeaveOut));
                    }
                }
                button("Cancel", "Nothing is imported", Answer::Cancel);
            });
        });
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return Some(Answer::Cancel);
    }
    answer
}

#[cfg(test)]
#[path = "import_tests.rs"]
pub(crate) mod tests;
