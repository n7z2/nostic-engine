//! The game's icon, Project Settings > Description > Icon: a picture in the game's
//! `assets/`, read into a square, given at the sizes Windows shows, on the game
//! program's window ([`GameIconPlugin`]) and in an exported program
//! ([`crate::export::program_details`]). Unreal: Platforms > Windows > Game Icon, the
//! icon a packaged game's exe and window have.
//!
//! Made larger it keeps its pixels sharp (a small, pixel-art picture stays as drawn);
//! made smaller its pixels are blended. A picture that isn't square is set in the
//! middle of a clear square.

use std::path::Path;

use bevy::{
    prelude::*,
    window::PrimaryWindow,
    winit::WinitWindows,
};
use image::{imageops::FilterType, RgbaImage};

use crate::project::ProjectSettings;

/// The kinds of picture an icon can be, by their file endings.
pub const ICON_PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "tga", "bmp"];

/// Whether `path` names a kind of picture an icon can be ([`ICON_PICTURES`]).
pub fn is_icon_picture(path: &str) -> bool {
    let ending = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ICON_PICTURES.contains(&ending.as_str())
}

/// A game's icon, read from its picture.
#[derive(Clone, Debug, PartialEq)]
pub struct GameIcon {
    /// The picture, square, as large as its longer side.
    pub picture: RgbaImage,
}

impl GameIcon {
    /// The icon in `file`: a PNG, JPEG, TGA or BMP picture; why not if it can't be
    /// read.
    pub fn read(file: &Path) -> Result<Self, String> {
        if !is_icon_picture(&file.to_string_lossy()) {
            return Err(format!("{} isn't a picture an icon can be: a PNG, JPEG, TGA or BMP", file.display()));
        }
        let bytes = std::fs::read(file).map_err(|e| format!("Couldn't read the game's icon {}: {e}", file.display()))?;
        let picture = image::load_from_memory(&bytes).map_err(|e| format!("Couldn't read the game's icon {}: {e}", file.display()))?;
        Ok(Self::from_picture(picture.into_rgba8()))
    }

    /// `picture` as an icon: set in the middle of a clear square if it isn't one.
    pub fn from_picture(picture: RgbaImage) -> Self {
        let (width, height) = picture.dimensions();
        if width == height {
            return Self { picture };
        }
        let side = width.max(height);
        let mut square = RgbaImage::new(side, side);
        image::imageops::overlay(&mut square, &picture, ((side - width) / 2).into(), ((side - height) / 2).into());
        Self { picture: square }
    }

    /// The icon `settings` choose ([`ProjectSettings::icon`]), read from the game's
    /// `assets` folder; none if none is chosen.
    pub fn of_project(settings: &ProjectSettings, assets: &Path) -> Result<Option<Self>, String> {
        let chosen = settings.description.icon.trim();
        if chosen.is_empty() {
            return Ok(None);
        }
        Self::read(&assets.join(chosen)).map(Some)
    }

    /// The icon `size` pixels square: its pixels kept sharp when it's made larger,
    /// blended when it's made smaller.
    pub fn at_size(&self, size: u32) -> RgbaImage {
        let size = size.max(1);
        let side = self.picture.width();
        if side == size {
            return self.picture.clone();
        }
        let filter = if size > side { FilterType::Nearest } else { FilterType::Triangle };
        image::imageops::resize(&self.picture, size, size, filter)
    }

    /// The icon `size` pixels square, for a window.
    fn window_icon(&self, size: u32) -> Option<winit::window::Icon> {
        let picture = self.at_size(size);
        let (width, height) = picture.dimensions();
        winit::window::Icon::from_rgba(picture.into_raw(), width, height).ok()
    }
}

/// Puts the game's icon ([`ProjectSettings::icon`]) on the program's main window once
/// it's open: its title bar's, and on Windows the taskbar's, at the sizes the screen's
/// scale needs. Said in the log when the icon can't be read; the window keeps the
/// system's. The game program adds it (`nos_game`); the editor keeps its own window's.
/// Unreal: the packaged game's window icon.
pub struct GameIconPlugin;

impl Plugin for GameIconPlugin {
    fn build(&self, app: &mut App) {
        // Until it's put: it reaches the window on the main thread.
        app.add_systems(Update, put_icon_on_window.run_if(not(resource_exists::<IconPut>)));
    }
}

/// The main window has had its icon put on it (or there was none to put).
#[derive(Resource)]
struct IconPut;

fn put_icon_on_window(
    mut commands: Commands,
    project: Option<Res<ProjectSettings>>,
    system: Option<NonSend<WinitWindows>>,
    main: Query<Entity, With<PrimaryWindow>>,
) {
    let Some(window) = main.single().ok().and_then(|main| system.as_ref()?.get_window(main)) else {
        return;
    };
    commands.insert_resource(IconPut);
    let Some(project) = project else {
        return;
    };
    let icon = match GameIcon::of_project(&project, &crate::asset_root()) {
        Ok(Some(icon)) => icon,
        Ok(None) => return,
        Err(why) => {
            warn!("{why}; the window keeps the system's icon");
            return;
        }
    };
    // Windows draws the title bar's 16 points and the taskbar's 32 at the screen's scale.
    let scale = window.scale_factor().max(1.0);
    let small = (16.0 * scale).round() as u32;
    window.set_window_icon(icon.window_icon(small));
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowExtWindows;
        window.set_taskbar_icon(icon.window_icon((32.0 * scale).round() as u32));
    }
    info!("The window's icon is {}", project.description.icon.trim());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ProjectDescription;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_game_icon_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A picture `width` by `height`, red on the left half, clear on the right.
    fn picture(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, _| if x < width / 2 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 0, 0]) })
    }

    #[test]
    fn an_icon_is_read_from_its_picture_and_given_at_each_size() {
        let dir = folder("read");
        picture(32, 32).save(dir.join("icon.png")).unwrap();
        let settings = |icon: &str| ProjectSettings { description: ProjectDescription { icon: icon.into(), ..default() }, ..default() };
        let icon = GameIcon::of_project(&settings(" icon.png "), &dir).unwrap().expect("chosen");
        assert_eq!(icon.picture, picture(32, 32));

        // Larger: each pixel a sharp block; smaller: blended.
        let large = icon.at_size(256);
        assert_eq!(large.dimensions(), (256, 256));
        assert_eq!((large.get_pixel(127, 9).0, large.get_pixel(128, 9).0), ([255, 0, 0, 255], [0, 0, 0, 0]), "sharp at the edge");
        let small = icon.at_size(16);
        assert_eq!((small.dimensions(), small.get_pixel(0, 0).0[0]), ((16, 16), 255));
        assert_eq!(icon.at_size(32), icon.picture, "its own size as it is");
        assert!(icon.window_icon(20).is_some());

        // None chosen; one that isn't there or isn't a picture is said with its name.
        assert_eq!(GameIcon::of_project(&settings(""), &dir), Ok(None));
        let why = GameIcon::of_project(&settings("gone.png"), &dir).unwrap_err();
        assert!(why.contains("gone.png"), "{why}");
        std::fs::write(dir.join("not.png"), "not a picture").unwrap();
        assert!(GameIcon::of_project(&settings("not.png"), &dir).unwrap_err().contains("not.png"));
        let why = GameIcon::of_project(&settings("icon.hdr"), &dir).unwrap_err();
        assert!(why.contains("PNG, JPEG, TGA or BMP"), "{why}");
        assert!(is_icon_picture("Icons/Game.PNG") && !is_icon_picture("levels/Hall.level.ron"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_picture_that_isnt_square_is_set_in_the_middle_of_a_clear_one() {
        let icon = GameIcon::from_picture(RgbaImage::from_pixel(4, 2, image::Rgba([0, 0, 255, 255])));
        assert_eq!(icon.picture.dimensions(), (4, 4));
        let rows: Vec<u8> = (0..4).map(|y| icon.picture.get_pixel(0, y).0[3]).collect();
        assert_eq!(rows, [0, 255, 255, 0], "clear above and below");
    }
}
