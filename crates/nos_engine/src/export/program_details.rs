//! The game's name, version, company, copyright and icon (Project Settings >
//! Description) written into its exported program as Windows reads them: the icon
//! Explorer and the taskbar show, and the program's Properties > Details (File
//! description, Product name, Product and File version, Copyright, Original filename;
//! its company in Task Manager's details). Unreal: the icon and version resource a
//! packaged game's exe is built with, from Project Settings > Description and
//! Platforms > Windows > Game Icon.
//!
//! Written into the program after it's copied, with Windows' own functions for a
//! program's resources (`BeginUpdateResourceW`, `UpdateResourceW`,
//! `EndUpdateResourceW`), so making a game needs no resource compiler and the same
//! program serves every game: the icon as Windows icons of [`ICON_SIZES`] (the
//! largest kept as a PNG inside, as Windows' own are), the details as a version
//! resource in US English. Only a Windows program has them; another is left as it is.

use std::path::Path;

use crate::{game_icon::GameIcon, project::ProjectSettings};

/// The sizes of the icons written, in pixels: the title bar's and Explorer's at each
/// screen scale, up to its largest view.
pub const ICON_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

/// What Windows says about an exported program.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgramDetails {
    /// The game's name: its description and product name.
    pub name: String,
    /// [`crate::project::ProjectDescription::version`], as the text shown and as numbers.
    pub version: String,
    pub company: String,
    pub copyright: String,
    /// The program's file name (`Game.exe`).
    pub file_name: String,
    pub icon: Option<GameIcon>,
}

impl ProgramDetails {
    /// The details `settings` give the game named `name` whose program is
    /// `file_name`, its icon read from the project's `assets`; why not if the icon
    /// chosen can't be read.
    pub fn of_project(settings: &ProjectSettings, assets: &Path, name: &str, file_name: &str) -> Result<Self, String> {
        let description = &settings.description;
        let icon = GameIcon::of_project(settings, assets)
            .map_err(|why| format!("{why} (Project Settings > Description > Icon)"))?;
        Ok(Self {
            name: name.trim().to_owned(),
            // None written is a new project's.
            version: match description.version.trim() {
                "" => crate::project::DEFAULT_VERSION.to_owned(),
                version => version.to_owned(),
            },
            company: description.company.trim().to_owned(),
            copyright: description.copyright.trim().to_owned(),
            file_name: file_name.to_owned(),
            icon,
        })
    }

    /// Writes them into the Windows program `program`, over any it had; nothing
    /// written into a program that isn't one ([`is_windows_program`]).
    pub fn write_into(&self, program: &Path) -> Result<(), String> {
        if !is_windows_program(program) {
            return Ok(());
        }
        let mut resources = vec![(RT_VERSION, 1, self.version_resource())];
        if let Some(icon) = &self.icon {
            let (group, icons) = icon_resources(icon);
            resources.extend(icons.into_iter().enumerate().map(|(i, icon)| (RT_ICON, i as u16 + 1, icon)));
            resources.push((RT_GROUP_ICON, 1, group));
        }
        write_resources(program, &resources)
            .map_err(|e| format!("Couldn't write the game's icon and details into {}: {e}", program.display()))
    }

    /// The version resource (`VS_VERSIONINFO`): the numbers, then the texts in US
    /// English, Unicode.
    fn version_resource(&self) -> Vec<u8> {
        let [a, b, c, d] = version_numbers(&self.version).map(u32::from);
        let (high, low) = ((a << 16) | b, (c << 16) | d);
        let mut fixed = Vec::new();
        for word in [
            0xFEEF_04BD, // its signature
            0x0001_0000, // the layout's version
            high,
            low, // file version
            high,
            low,         // product version
            0x3F,        // the flags that mean something
            0,           // none of them (not a debug or pre-release build)
            0x0004_0004, // for Windows NT, 32 or 64 bits
            1,           // a program
            0,
            0,
            0, // no subtype, no date
        ] {
            fixed.extend(word.to_le_bytes());
        }
        let mut texts: Vec<(&str, &str)> = vec![
            ("FileDescription", &self.name),
            ("FileVersion", &self.version),
            ("InternalName", &self.name),
            ("OriginalFilename", &self.file_name),
            ("ProductName", &self.name),
            ("ProductVersion", &self.version),
        ];
        if !self.company.is_empty() {
            texts.push(("CompanyName", &self.company));
        }
        if !self.copyright.is_empty() {
            texts.push(("LegalCopyright", &self.copyright));
        }
        let strings = texts.into_iter().map(|(key, text)| block(key, Value::Text(text), &[])).collect::<Vec<_>>();
        let table = block(LANGUAGE_TEXT, Value::None, &strings);
        let string_info = block("StringFileInfo", Value::None, &[table]);
        let translation = [LANGUAGE, CODE_PAGE].iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>();
        let var = block("Translation", Value::Binary(&translation), &[]);
        let var_info = block("VarFileInfo", Value::None, &[var]);
        block("VS_VERSION_INFO", Value::Binary(&fixed), &[string_info, var_info])
    }
}

/// `version` as Windows' four numbers: the number each part between dots starts
/// with ("2.1 beta" is 2.1.0.0), 0 for one that doesn't, past four left out.
pub fn version_numbers(version: &str) -> [u16; 4] {
    let mut numbers = [0; 4];
    for (number, part) in numbers.iter_mut().zip(version.trim().split('.')) {
        let digits: String = part.trim().chars().take_while(char::is_ascii_digit).collect();
        *number = digits.parse::<u32>().map(|n| n.min(u16::MAX.into()) as u16).unwrap_or(0);
    }
    numbers
}

/// Whether `program` is a Windows program (it starts as one does, with `MZ`).
pub fn is_windows_program(program: &Path) -> bool {
    use std::io::Read;
    let mut start = [0; 2];
    std::fs::File::open(program).and_then(|mut file| file.read_exact(&mut start)).is_ok() && start == *b"MZ"
}

/// The kinds of resource written. Windows: `RT_ICON`, `RT_GROUP_ICON`, `RT_VERSION`.
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
/// US English, Unicode: the language and code page of the texts.
const LANGUAGE: u16 = 0x0409;
const CODE_PAGE: u16 = 1200;
const LANGUAGE_TEXT: &str = "040904B0";

/// What a block of the version resource holds after its name.
enum Value<'a> {
    None,
    Text(&'a str),
    Binary(&'a [u8]),
}

/// A block of the version resource: its length, its value's, whether that's text,
/// its name, its value and the blocks in it, each starting on 4 bytes.
fn block(key: &str, value: Value, children: &[Vec<u8>]) -> Vec<u8> {
    let (value_bytes, value_length, is_text) = match value {
        Value::None => (Vec::new(), 0, true),
        // Its length in characters, the ending 0 counted.
        Value::Text(text) => (utf16_bytes(text), text.encode_utf16().count() as u16 + 1, true),
        Value::Binary(bytes) => (bytes.to_vec(), bytes.len() as u16, false),
    };
    let mut out = vec![0, 0];
    out.extend(value_length.to_le_bytes());
    out.extend(u16::from(is_text).to_le_bytes());
    out.extend(utf16_bytes(key));
    pad(&mut out);
    out.extend(value_bytes);
    for child in children {
        pad(&mut out);
        out.extend(child);
    }
    let length = out.len() as u16;
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

/// `text` in UTF-16 with its ending 0.
fn utf16_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn pad(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

/// The icon group (`GRPICONDIR`) and its icons of [`ICON_SIZES`], numbered from 1:
/// the largest a PNG, the others 32-bit bitmaps with their mask, as `.ico` files hold
/// them.
fn icon_resources(icon: &GameIcon) -> (Vec<u8>, Vec<Vec<u8>>) {
    let icons: Vec<Vec<u8>> = ICON_SIZES
        .iter()
        .map(|&size| {
            let picture = icon.at_size(size);
            if size >= 256 {
                png_bytes(&picture)
            } else {
                bitmap_bytes(&picture)
            }
        })
        .collect();
    let mut group = Vec::new();
    for word in [0u16, 1, ICON_SIZES.len() as u16] {
        group.extend(word.to_le_bytes());
    }
    for (i, (size, bytes)) in ICON_SIZES.iter().zip(&icons).enumerate() {
        // 256 is written 0.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        group.extend([side, side, 0, 0]);
        group.extend(1u16.to_le_bytes()); // planes
        group.extend(32u16.to_le_bytes()); // bits a pixel
        group.extend((bytes.len() as u32).to_le_bytes());
        group.extend((i as u16 + 1).to_le_bytes());
    }
    (group, icons)
}

fn png_bytes(picture: &image::RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    // Writing into memory only fails on a picture with no pixels, which an icon isn't.
    let _ = picture.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png);
    bytes
}

/// A 32-bit bitmap as an icon holds it: its header (twice as tall, for the mask), its
/// rows from the bottom up in blue, green, red, alpha, then the mask (a bit for each
/// clear pixel, rows of whole 4 bytes).
fn bitmap_bytes(picture: &image::RgbaImage) -> Vec<u8> {
    let (width, height) = picture.dimensions();
    let mask_row = width.div_ceil(32) * 4;
    let mut out = Vec::new();
    out.extend(40u32.to_le_bytes());
    out.extend((width as i32).to_le_bytes());
    out.extend((height as i32 * 2).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // not compressed
    out.extend((width * height * 4 + mask_row * height).to_le_bytes());
    out.extend([0; 16]); // no resolution or colour table
    for y in (0..height).rev() {
        for x in 0..width {
            let [r, g, b, a] = picture.get_pixel(x, y).0;
            out.extend([b, g, r, a]);
        }
    }
    for y in (0..height).rev() {
        let mut row = vec![0u8; mask_row as usize];
        for x in 0..width {
            if picture.get_pixel(x, y).0[3] == 0 {
                row[(x / 8) as usize] |= 0x80 >> (x % 8);
            }
        }
        out.extend(row);
    }
    out
}

#[cfg(windows)]
fn write_resources(program: &Path, resources: &[(u16, u16, Vec<u8>)]) -> std::io::Result<()> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt};

    #[link(name = "kernel32")]
    extern "system" {
        fn BeginUpdateResourceW(file: *const u16, delete_existing: i32) -> *mut c_void;
        fn UpdateResourceW(update: *mut c_void, kind: *const u16, name: *const u16, language: u16, data: *const c_void, size: u32) -> i32;
        fn EndUpdateResourceW(update: *mut c_void, discard: i32) -> i32;
    }
    let file: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    // A number in place of a resource's kind or name (Windows' MAKEINTRESOURCE).
    let number = |n: u16| n as usize as *const u16;
    // SAFETY: `file` ends with 0; each resource's bytes live through the call; the
    // handle is ended once, discarding what was written if a step failed.
    unsafe {
        let update = BeginUpdateResourceW(file.as_ptr(), 0);
        if update.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        for (kind, name, bytes) in resources {
            if UpdateResourceW(update, number(*kind), number(*name), LANGUAGE, bytes.as_ptr().cast(), bytes.len() as u32) == 0 {
                let why = std::io::Error::last_os_error();
                EndUpdateResourceW(update, 1);
                return Err(why);
            }
        }
        if EndUpdateResourceW(update, 0) == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn write_resources(_program: &Path, _resources: &[(u16, u16, Vec<u8>)]) -> std::io::Result<()> {
    Err(std::io::Error::other("a program's Windows resources are only written on Windows"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ProjectDescription;
    use bevy::prelude::default;

    #[test]
    fn a_version_is_read_as_windows_four_numbers() {
        assert_eq!(version_numbers("1.0.0.0"), [1, 0, 0, 0]);
        assert_eq!(version_numbers(" 2.1 beta "), [2, 1, 0, 0]);
        assert_eq!(version_numbers("3.x.7.8.9"), [3, 0, 7, 8], "a part without a number is 0, past four left out");
        assert_eq!(version_numbers("99999"), [u16::MAX, 0, 0, 0]);
        assert_eq!(version_numbers(""), [0; 4]);
    }

    #[test]
    fn the_icons_are_each_size_with_a_group_naming_them() {
        let icon = GameIcon::from_picture(image::RgbaImage::from_fn(8, 8, |x, _| image::Rgba([200, 100, 50, if x < 4 { 255 } else { 0 }])));
        let (group, icons) = icon_resources(&icon);
        assert_eq!(icons.len(), ICON_SIZES.len());
        assert_eq!(group.len(), 6 + 14 * ICON_SIZES.len());
        assert_eq!(&group[..6], &[0, 0, 1, 0, ICON_SIZES.len() as u8, 0]);
        let entry = |i: usize| &group[6 + 14 * i..6 + 14 * (i + 1)];
        assert_eq!(entry(0)[0], 16);
        assert_eq!(entry(5)[0], 0, "256 is written 0");
        assert_eq!(u32::from_le_bytes(entry(2)[8..12].try_into().unwrap()) as usize, icons[2].len());
        assert_eq!(u16::from_le_bytes(entry(5)[12..14].try_into().unwrap()), 6, "numbered from 1");
        assert!(icons[5].starts_with(b"\x89PNG"), "the largest a PNG");
        // 16 by 16: the header, 4 bytes a pixel, a mask row of 4 bytes each.
        assert_eq!(icons[0].len(), 40 + 16 * 16 * 4 + 16 * 4);
        let first_pixel = &icons[0][40..44];
        assert_eq!(first_pixel, [50, 100, 200, 255], "blue, green, red, alpha");
        let mask_row = &icons[0][40 + 16 * 16 * 4..][..4];
        assert_eq!(mask_row, [0x00, 0xFF, 0, 0], "the clear right half in the mask");
    }

    #[test]
    fn the_version_resource_holds_each_text_on_4_bytes() {
        let settings = ProjectSettings {
            description: ProjectDescription { version: "2.1".into(), company: "Night Shift".into(), ..default() },
            ..default()
        };
        let details = ProgramDetails::of_project(&settings, Path::new("."), " The Flat ", "The Flat.exe").unwrap();
        assert_eq!((details.name.as_str(), details.copyright.as_str(), details.icon.is_none()), ("The Flat", "", true));
        let mut unversioned = settings.clone();
        unversioned.description.version = " ".into();
        let none = ProgramDetails::of_project(&unversioned, Path::new("."), "The Flat", "The Flat.exe").unwrap();
        assert_eq!(none.version, crate::project::DEFAULT_VERSION, "none written is a new project's");
        let bytes = details.version_resource();
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]) as usize, bytes.len(), "its length is the whole");
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 52, "the numbers' block");
        let find = |text: &str| {
            let wide = utf16_bytes(text);
            bytes.windows(wide.len()).position(|w| w == wide.as_slice())
        };
        for text in ["VS_VERSION_INFO", "StringFileInfo", "040904B0", "ProductName", "The Flat.exe", "Night Shift", "VarFileInfo"] {
            assert!(find(text).is_some(), "{text}");
        }
        assert!(find("LegalCopyright").is_none(), "none without one");
        // The numbers just after the name, on 4 bytes: 2.1.0.0.
        let fixed = find("VS_VERSION_INFO").unwrap() + utf16_bytes("VS_VERSION_INFO").len();
        let fixed = fixed.next_multiple_of(4);
        let word = |at: usize| u32::from_le_bytes(bytes[fixed + at * 4..fixed + at * 4 + 4].try_into().unwrap());
        assert_eq!((word(0), word(2), word(3)), (0xFEEF_04BD, 2 << 16 | 1, 0));
        // Each text's key starts on 4 bytes.
        assert_eq!((find("ProductName").unwrap() - 6) % 4, 0);
    }

    #[test]
    fn a_program_that_isnt_a_windows_one_is_left_as_it_is() {
        let dir = std::env::temp_dir().join(format!("nos_program_details_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("game");
        std::fs::write(&program, "#!/bin/sh").unwrap();
        let details = ProgramDetails::of_project(&ProjectSettings::default(), &dir, "Game", "game").unwrap();
        details.write_into(&program).unwrap();
        assert_eq!(std::fs::read(&program).unwrap(), b"#!/bin/sh");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The icon and details written into a copy of this test program, read back as
    /// Explorer reads them, and the copy still runs.
    #[cfg(windows)]
    #[test]
    fn the_icon_and_details_are_written_into_a_windows_program_as_it_reads_them() {
        use std::{ffi::c_void, os::windows::ffi::OsStrExt};
        #[link(name = "version")]
        extern "system" {
            fn GetFileVersionInfoSizeW(file: *const u16, handle: *mut u32) -> u32;
            fn GetFileVersionInfoW(file: *const u16, handle: u32, length: u32, data: *mut c_void) -> i32;
            fn VerQueryValueW(block: *const c_void, sub_block: *const u16, buffer: *mut *mut c_void, length: *mut u32) -> i32;
        }
        #[link(name = "shell32")]
        extern "system" {
            fn ExtractIconExW(file: *const u16, index: i32, large: *mut isize, small: *mut isize, icons: u32) -> u32;
        }
        let wide = |text: &str| std::ffi::OsStr::new(text).encode_wide().chain([0]).collect::<Vec<u16>>();

        let dir = std::env::temp_dir().join(format!("nos_program_details_win_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        image::RgbaImage::from_pixel(32, 32, image::Rgba([180, 120, 40, 255])).save(dir.join("assets/icon.png")).unwrap();
        let program = dir.join("The Flat.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let settings = ProjectSettings {
            description: ProjectDescription {
                version: "2.1.3 beta".into(),
                company: "Night Shift".into(),
                copyright: "© 2027 Night Shift".into(),
                icon: "icon.png".into(),
                ..default()
            },
            ..default()
        };
        let details = ProgramDetails::of_project(&settings, &dir.join("assets"), "The Flat", "The Flat.exe").unwrap();
        details.write_into(&program).unwrap();

        let file: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: each call is given its buffers' real lengths; the texts read are
        // within the block read, of the lengths Windows gives.
        let (texts, numbers, icons) = unsafe {
            let size = GetFileVersionInfoSizeW(file.as_ptr(), std::ptr::null_mut());
            assert!(size > 0, "a version resource: {}", std::io::Error::last_os_error());
            let mut data = vec![0u8; size as usize];
            assert_ne!(GetFileVersionInfoW(file.as_ptr(), 0, size, data.as_mut_ptr().cast()), 0);
            let query = |path: &str| {
                let (mut at, mut length) = (std::ptr::null_mut(), 0);
                let found = VerQueryValueW(data.as_ptr().cast(), wide(path).as_ptr(), &mut at, &mut length) != 0;
                found.then(|| (at, length))
            };
            let text = |key: &str| {
                let (at, length) = query(&format!("\\StringFileInfo\\040904B0\\{key}")).unwrap_or_else(|| panic!("{key}"));
                let chars = std::slice::from_raw_parts(at as *const u16, length as usize);
                String::from_utf16_lossy(chars).trim_end_matches('\0').to_owned()
            };
            let texts: Vec<String> =
                ["ProductName", "FileDescription", "FileVersion", "CompanyName", "LegalCopyright", "OriginalFilename"].map(text).into();
            let (fixed, _) = query("\\").expect("the numbers");
            let fixed = std::slice::from_raw_parts(fixed as *const u32, 13);
            let icons = ExtractIconExW(file.as_ptr(), -1, std::ptr::null_mut(), std::ptr::null_mut(), 0);
            (texts, [fixed[0], fixed[2], fixed[3]], icons)
        };
        assert_eq!(texts, ["The Flat", "The Flat", "2.1.3 beta", "Night Shift", "© 2027 Night Shift", "The Flat.exe"]);
        assert_eq!(numbers, [0xFEEF_04BD, 2 << 16 | 1, 3 << 16]);
        assert_eq!(icons, 1, "one icon, as Explorer finds it");
        let listed = std::process::Command::new(&program).args(["--list", "--exact", "no such test"]).output().unwrap();
        assert!(listed.status.success(), "it still runs: {listed:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
