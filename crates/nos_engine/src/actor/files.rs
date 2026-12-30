//! The `files` group: a text file of the game's `assets/` read whole, and the files of a
//! folder of it found by their names, for what game code reads at run time that isn't
//! an asset of a kind the engine loads (a credits list, a game's own text files).
//! Like Unreal's `FFileHelper::LoadFileToString` and `IFileManager::FindFilesRecursive`
//! (rule 14). Only `assets/` is read: a path that leaves it (`..`, a drive, one from
//! the root) reads nothing.

use std::path::Path;

use super::group::FilesGroup;

impl FilesGroup<'_, '_> {
    /// The text of a file of `assets/` by its path there ("Sounds/CREDITS.md"; `\` is
    /// read as `/`), whole, without the mark some editors put first (a UTF-8 BOM).
    /// None if there's no such file, it can't be read or isn't UTF-8 text, or the path
    /// leaves `assets/` (said in the log, after the actor's name). Read from the file
    /// each time it's asked, so a file changed while playing is read as it is now.
    /// Unreal: `FFileHelper::LoadFileToString`;
    /// Unity: `Resources.Load<TextAsset>`; Godot: `FileAccess.get_file_as_string`.
    pub fn load_text(self, path: &str) -> Option<String> {
        if inside(path).is_none() {
            self.ctx.log().warning(&format!("files.load_text: \"{path}\" leaves assets/: nothing read"));
            return None;
        }
        load_text_in(&crate::asset_root(), path)
    }

    /// The files in a folder of `assets/` ("" for all of it) whose names are `name`,
    /// in any case, `*` standing for any letters and `?` for one ("CREDITS.md",
    /// "*.level.ron"; "" or "*" for every file), with those in the folders inside it
    /// too when `subfolders`. As paths from `assets/` with `/` ("Sounds/CREDITS.md"),
    /// in order of their paths in any case. Hidden files and folders (a name that
    /// starts with `.`) are left out, and so are folders linked from elsewhere; none
    /// if the folder isn't there or leaves `assets/` (said in the log). Unreal:
    /// `IFileManager::FindFilesRecursive` (`FindFiles` without subfolders); Unity:
    /// `Directory.GetFiles`; Godot: `DirAccess.get_files_at`.
    pub fn find(self, folder: &str, name: &str, subfolders: bool) -> Vec<String> {
        if inside(folder).is_none() {
            self.ctx.log().warning(&format!("files.find: \"{folder}\" leaves assets/: nothing found"));
            return Vec::new();
        }
        find_in(&crate::asset_root(), folder, name, subfolders)
    }
}

/// `path` as a path inside a folder, its parts joined with `/`; none if it leaves it:
/// a part that's `..`, a drive (`C:`) or a path from the root.
fn inside(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if path.starts_with('/') || path.contains(':') {
        return None;
    }
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    if parts.contains(&"..") {
        return None;
    }
    Some(parts.join("/"))
}

/// [`FilesGroup::load_text`] of the `assets/` at `root`.
pub(crate) fn load_text_in(root: &Path, path: &str) -> Option<String> {
    let path = inside(path).filter(|path| !path.is_empty())?;
    let bytes = std::fs::read(root.join(&path)).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    Some(text.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(text))
}

/// [`FilesGroup::find`] of the `assets/` at `root`.
pub(crate) fn find_in(root: &Path, folder: &str, name: &str, subfolders: bool) -> Vec<String> {
    let Some(folder) = inside(folder) else { return Vec::new() };
    let pattern: Vec<char> = name.to_lowercase().chars().collect();
    let mut found = Vec::new();
    let start = if folder.is_empty() { root.to_path_buf() } else { root.join(&folder) };
    look_in(&start, &folder, &pattern, subfolders, &mut found);
    found.sort_by_key(|path| path.to_lowercase());
    found
}

fn look_in(dir: &Path, at: &str, pattern: &[char], subfolders: bool, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        // A name that isn't text, or has a line break in it, can't be given back.
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
        if name.starts_with('.') || name.contains(['\n', '\r']) {
            continue;
        }
        let Ok(kind) = entry.file_type() else { continue };
        let path = if at.is_empty() { name.clone() } else { format!("{at}/{name}") };
        if kind.is_dir() {
            if subfolders {
                look_in(&entry.path(), &path, pattern, subfolders, found);
            }
        } else if (kind.is_file() || (kind.is_symlink() && entry.path().is_file())) && matches(pattern, &name.to_lowercase()) {
            found.push(path);
        }
    }
}

/// Whether `name` is `pattern` (both in small letters), `*` any letters, `?` one;
/// an empty pattern is every name.
fn matches(pattern: &[char], name: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }
    let name: Vec<char> = name.chars().collect();
    // The usual wildcard walk, going back to the last `*` on a mismatch.
    let (mut p, mut n, mut star, mut from) = (0, 0, None, 0);
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            from = n;
            p += 1;
        } else if let Some(s) = star {
            p = s + 1;
            from += 1;
            n = from;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_engine_files_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(root: &Path, path: &str, bytes: &[u8]) {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }

    /// A text file read whole, its BOM left out, `\` read as `/`; nothing for a file
    /// that isn't there or isn't text, a folder, an empty path, or a path out of the
    /// folder.
    #[test]
    fn a_text_file_is_read_from_the_folder_only() {
        let root = folder("load");
        let assets = root.join("assets");
        write(&assets, "Sounds/CREDITS.md", "# Sounds\n\n| a | b |\n".as_bytes());
        write(&assets, "bom.txt", "\u{feff}first line".as_bytes());
        write(&assets, "picture.png", &[0x89, b'P', b'N', b'G', 0xff, 0xfe]);
        write(&root, "secret.txt", b"outside");
        assert_eq!(load_text_in(&assets, "Sounds/CREDITS.md").as_deref(), Some("# Sounds\n\n| a | b |\n"));
        assert_eq!(load_text_in(&assets, "Sounds\\CREDITS.md").as_deref(), Some("# Sounds\n\n| a | b |\n"));
        assert_eq!(load_text_in(&assets, "./Sounds//CREDITS.md").as_deref(), Some("# Sounds\n\n| a | b |\n"));
        assert_eq!(load_text_in(&assets, "bom.txt").as_deref(), Some("first line"));
        for none in ["picture.png", "missing.txt", "Sounds", "", "../secret.txt", "Sounds/../../secret.txt"] {
            assert_eq!(load_text_in(&assets, none), None, "{none}");
        }
        let whole = root.join("secret.txt").to_string_lossy().into_owned();
        assert_eq!(load_text_in(&assets, &whole), None, "a whole path");
        assert_eq!(load_text_in(&assets, "/secret.txt"), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Files found by name in any case, with wildcards, in a folder or under it, as
    /// paths from the folder in order; hidden ones left out; none out of the folder.
    #[test]
    fn files_are_found_by_name_under_a_folder() {
        let root = folder("find");
        let assets = root.join("assets");
        for file in [
            "Sounds/CREDITS.md",
            "Sounds/Doors/credits.MD",
            "Models/CREDITS.md",
            "CREDITS.md",
            "levels/Hall.level.ron",
            "levels/Hall.navmesh",
            "levels/Old/Cellar.level.ron",
            ".hidden/CREDITS.md",
            "Sounds/.CREDITS.md",
        ] {
            write(&assets, file, b"x");
        }
        write(&root, "CREDITS.md", b"outside");
        let find = |folder: &str, name: &str, subfolders: bool| find_in(&assets, folder, name, subfolders);
        assert_eq!(find("", "CREDITS.md", true), ["CREDITS.md", "Models/CREDITS.md", "Sounds/CREDITS.md", "Sounds/Doors/credits.MD"]);
        assert_eq!(find("", "credits.md", false), ["CREDITS.md"], "only the folder's own");
        assert_eq!(find("Sounds", "CREDITS.md", true), ["Sounds/CREDITS.md", "Sounds/Doors/credits.MD"]);
        assert_eq!(find("levels", "*.level.ron", true), ["levels/Hall.level.ron", "levels/Old/Cellar.level.ron"]);
        assert_eq!(find("levels\\", "Hall.*", false), ["levels/Hall.level.ron", "levels/Hall.navmesh"]);
        assert_eq!(find("levels", "H?ll.navmesh", false), ["levels/Hall.navmesh"]);
        assert_eq!(find("levels", "", false), find("levels", "*", false), "every file");
        assert_eq!(find("levels", "*", false).len(), 2);
        assert!(find("levels", "Hall", false).is_empty(), "a whole name, not a part");
        assert!(find("missing", "*", true).is_empty());
        assert!(find("..", "CREDITS.md", false).is_empty(), "nothing out of the folder");
        assert!(find("Sounds/../..", "*", true).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn wildcards_match_whole_names() {
        let m = |pattern: &str, name: &str| matches(&pattern.chars().collect::<Vec<_>>(), name);
        assert!(m("*", "") && m("", "anything") && m("a*", "a") && m("*b", "ab") && m("a*b*c", "axxbyyc"));
        assert!(m("*.md", "credits.md") && !m("*.md", "credits.mdx") && m("**x", "x"));
        assert!(!m("a?", "a") && m("a?", "ab") && !m("abc", "ab") && !m("ab", "abc"));
    }
}
