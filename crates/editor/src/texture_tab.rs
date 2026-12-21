//! Textures opened in the editor: the **Texture** tab, with the open ones in a strip at its
//! top. (Unreal: the Texture Editor.)
//!
//! - On the left the picture as the engine prepared it with its import settings
//!   (`nos_engine::render::texture_facts`): fit to the tab or at its own size, zoomed by
//!   the wheel to the pixel, always blocky (never smoothed, whatever Up Close says, so
//!   each pixel is seen), moved by a drag. One of its smaller copies (mipmaps) instead,
//!   stretched to the same size; its channels one by one; what's see-through on squares.
//! - On the right the same import settings as in the Import Settings tab, with the same
//!   undo steps (`import_settings`), what it is (its sizes, mipmaps, memory) and what
//!   uses it.
//! - A change counts at once, and the picture follows once the engine has read it again.
//! - Nothing is drawn for one that isn't shown; its picture is made again only when its
//!   file, its settings, the copy or the channels shown change, on another thread, so a
//!   big one doesn't hold the editor up.

use std::path::Path;

use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    tasks::{block_on, futures_lite::future, AsyncComputeTaskPool, Task},
};
use bevy_egui::{egui, EguiUserTextures};
use nos_engine::{
    import::{ImportSettings, TextureImport},
    project::ProjectSettings,
    render::texture_facts::{level_pixels, TextureFacts, TextureFiles},
};

use crate::{
    asset_picker::{dropdown_button, dropdown_menu},
    content::{after_move, shown_name, ContentKind},
    details::{self, Files, Panel},
    details_view::DetailsViewOptions,
    import_settings::{self, Shown},
    layout::EditorTab,
    model_tab::{bytes, grouped},
    property_menu,
    references::{describe, is_in, referencers},
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    ui::{assets_root, EditorState},
};

/// The channels: red, green, blue, opacity.
type Channels = [bool; 4];

/// How the picture is placed in the tab.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    /// As big as fits, wherever the tab's size goes.
    fit: bool,
    /// Points of the tab a pixel of it (at its full size) takes.
    zoom: f32,
    /// From the tab's middle to the picture's.
    offset: egui::Vec2,
}

impl Default for View {
    fn default() -> Self {
        Self { fit: true, zoom: 1.0, offset: egui::Vec2::ZERO }
    }
}

/// What a picture is made of: the texture as prepared then, the copy, the channels.
type MadeOf = (u32, usize, Channels);

/// A picture being made, and what its texture is as it's being made.
struct Making {
    of: MadeOf,
    /// What it is, if that was read again; the picture; which copy that is.
    task: Task<(Option<TextureFacts>, Option<Image>, usize)>,
}

/// The picture egui draws: one copy of the texture, with the channels shown.
struct Picture {
    image: Handle<Image>,
    id: egui::TextureId,
    of: MadeOf,
}

/// A texture open in the tab.
struct OpenTexture {
    settings: Shown,
    /// The engine's, as it's used: held, so it stays read while it's open.
    texture: Option<Handle<Image>>,
    /// How often it was prepared when it was last looked at.
    prepared: Option<u32>,
    facts: Option<TextureFacts>,
    picture: Option<Picture>,
    making: Option<Making>,
    /// The copy shown can't be: its pixels aren't kept so.
    unshowable: bool,
    /// The copy shown: 0 for itself.
    level: usize,
    channels: Channels,
    view: View,
    /// Its file's size.
    disk: Option<u64>,
    /// What used it as it was opened: a name and more about it.
    used_by: Vec<(String, String)>,
    dragging: bool,
}

/// The textures open in the editor.
#[derive(Default)]
pub struct OpenTextures {
    open: Vec<OpenTexture>,
    /// The one shown, of `open`.
    shown: usize,
    search: String,
    /// The tab was clicked last: Undo, Redo and its keys are its own.
    focused: bool,
    /// The squares behind what's see-through: in every window of the editor, as the pictures.
    squares: Option<(Handle<Image>, egui::TextureId)>,
}

/// The tab's own keys while it has them: not the level's then, nor the game's.
pub const KEYS: [Key; 1] = [Key::FocusSelected];

impl OpenTextures {
    fn shown(&self) -> Option<&OpenTexture> {
        self.open.get(self.shown)
    }

    /// The texture the keys are for, while the tab has them.
    pub fn with_keys(&self) -> Option<&str> {
        self.shown().filter(|_| self.focused).map(|one| one.settings.path.as_str())
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// The import settings shown of the texture at `path`, if it's open.
    pub(crate) fn settings_of(&mut self, path: &str) -> Option<&mut Shown> {
        self.open.iter_mut().map(|one| &mut one.settings).find(|settings| settings.path == path)
    }
}

/// The tab isn't drawn: what was typed counts, what's still dragged is dropped.
pub fn not_drawn(world: &mut World) {
    let_go(world, &assets_root());
    let textures = &mut world.resource_mut::<EditorState>().into_inner().textures;
    textures.focused = false;
    textures.open.iter_mut().for_each(|one| one.dragging = false);
}

/// The editor closes, or opens another level: what's typed and isn't written yet is kept.
pub fn keep_typed(world: &mut World) {
    let_go(world, &assets_root());
}

fn let_go(world: &mut World, root: &Path) {
    let open = &mut world.resource_mut::<EditorState>().into_inner().textures.open;
    let changed: Vec<_> = open.iter_mut().filter_map(|one| Some((one.settings.let_go()?, one.settings.path.clone()))).collect();
    for ((label, settings), path) in changed {
        import_settings::change(world, root, &path, label, &settings);
    }
}

/// Opens the texture at `path` in `assets/` in the Texture tab, or shows it if it's open.
pub fn open(world: &mut World, path: &str) {
    open_in(world, &assets_root(), path);
}

fn open_in(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    if world.resource_mut::<EditorState>().textures.settings_of(path).is_none() {
        if !matches!(ImportSettings::usual(path), Some(ImportSettings::Texture(_))) || !root.join(path).is_file() {
            world.resource_mut::<EditorState>().toasts.fail(format!("{path} isn't a texture that's there"));
            return;
        }
        let Some(settings) = Shown::read(root, path, 0.0) else { return };
        let texture = world.get_resource::<AssetServer>().map(|server| server.load(path.to_owned()));
        let used_by = referencers(world, root, path).iter().map(describe).collect();
        let disk = std::fs::metadata(root.join(path)).ok().map(|about| about.len());
        let one = OpenTexture {
            settings,
            texture,
            prepared: None,
            facts: None,
            picture: None,
            making: None,
            unshowable: false,
            level: 0,
            channels: [true; 4],
            view: default(),
            disk,
            used_by,
            dragging: false,
        };
        world.resource_mut::<EditorState>().textures.open.push(one);
    }
    let state = &mut *world.resource_mut::<EditorState>();
    state.textures.shown = state.textures.open.iter().position(|one| one.settings.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.textures.focused = true;
    state.open_tab = Some(EditorTab::Texture);
}

fn close(world: &mut World, path: &str) {
    let textures = &mut world.resource_mut::<EditorState>().into_inner().textures;
    let Some(at) = textures.open.iter().position(|one| one.settings.path == path) else { return };
    let one = textures.open.remove(at);
    if textures.shown > at || textures.shown == textures.open.len() {
        textures.shown = textures.shown.saturating_sub(1);
    }
    forget_picture(world, one.picture);
}

fn forget_picture(world: &mut World, picture: Option<Picture>) {
    if let (Some(picture), Some(mut textures)) = (picture, world.get_resource_mut::<EguiUserTextures>()) {
        textures.remove_image(&picture.image);
    }
}

/// After a file or folder was moved or renamed in Assets.
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let server = world.get_resource::<AssetServer>().cloned();
    for one in &mut world.resource_mut::<EditorState>().textures.open {
        if let Some(path) = after_move(&one.settings.path, from, to) {
            one.texture = server.as_ref().map(|server| server.load(path.clone()));
            one.settings.path = path;
        }
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let textures = &world.resource::<EditorState>().textures;
    let gone: Vec<String> = textures.open.iter().map(|one| one.settings.path.clone()).filter(|one| is_in(one, path)).collect();
    gone.iter().for_each(|one| close(world, one));
}

/// For screenshots: the copy shown (`--texture-mipmap 2`), the zoom in hundredths of a
/// point a pixel (`--texture-zoom 800`, around its middle) and the channels
/// (`--texture-channels "rgb"`).
pub fn set_up(world: &mut World, level: Option<usize>, zoom: Option<f32>, channels: Option<&str>) {
    let textures = &mut world.resource_mut::<EditorState>().into_inner().textures;
    let Some(one) = textures.open.get_mut(textures.shown) else { return };
    if let Some(level) = level {
        one.level = level;
    }
    if let Some(zoom) = zoom {
        one.view = View { fit: false, zoom: zoom / 100.0, offset: egui::Vec2::ZERO };
    }
    if let Some(channels) = channels {
        one.channels = ['r', 'g', 'b', 'a'].map(|letter| channels.to_lowercase().contains(letter));
    }
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "texture";

/// How wide the side with its settings is at first.
const SIDE: f32 = 330.0;

/// The least and most a pixel of it can take on the screen, in its pixels.
const ZOOMS: std::ops::RangeInclusive<f32> = 1.0 / 32.0..=128.0;

/// A square behind what's see-through, in points.
const SQUARE: f32 = 8.0;

/// What the tab's own buttons do, after it's drawn.
enum Act {
    Show(usize),
    Close(String),
    Reveal,
    Reimport,
    StartOver,
}

/// The Texture tab.
pub fn texture_tab(ui: &mut egui::Ui, world: &mut World) {
    tab_in(ui, world, &assets_root());
}

fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut textures = std::mem::take(&mut world.resource_mut::<EditorState>().textures);
    crate::data_assets::take_focus(ui, &mut textures.focused);
    let (mut act, mut change, mut forgotten) = (None, None, None);
    if textures.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No texture is open.\nDouble-click one in Assets."));
    } else {
        act = strip(ui, &textures);
        if textures.squares.is_none() {
            textures.squares = squares(world);
        }
        let squares = textures.squares.as_ref().map(|(_, id)| *id);
        let (focused, shown) = (textures.focused, textures.shown);
        let one = &mut textures.open[shown];
        forgotten = one.follow(world);
        let time = ui.input(|i| i.time);
        world.resource_mut::<EditorState>().import_settings.look_again(root, &mut one.settings, time);
        let before = one.settings.now.clone();
        act = bar(ui, one).or(act);
        if import_settings::notices(ui, world, &one.settings) {
            act = Some(Act::StartOver);
        }
        let side = egui::SidePanel::right("texture_side").default_width(SIDE).width_range(220.0..=560.0);
        side.frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO })).show_inside(ui, |ui| rows(ui, one, &mut textures.search, world));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| one.draw(ui, world, squares, focused));
        let dragged = import_settings::is_dragging_in(ui);
        one.settings.hold(before, dragged);
        // Once it's let go of.
        let busy = dragged || import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        change = if busy { None } else { one.settings.changed() };
    }
    let path = textures.shown().map(|one| one.settings.path.clone()).unwrap_or_default();
    world.resource_mut::<EditorState>().textures = textures;
    forget_picture(world, forgotten);
    if let Some((label, settings)) = change {
        import_settings::change(world, root, &path, label, &settings);
    }
    match act {
        Some(Act::Show(at)) => world.resource_mut::<EditorState>().textures.shown = at,
        Some(Act::Close(path)) => close(world, &path),
        Some(Act::Reveal) => world.resource_mut::<EditorState>().content.reveal(&path),
        Some(Act::Reimport) => crate::import::reimport_asset(world, &path),
        Some(Act::StartOver) => import_settings::start_over(world, root, &path),
        None => {}
    }
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

/// The open ones, the shown one lit.
fn strip(ui: &mut egui::Ui, textures: &OpenTextures) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in textures.open.iter().enumerate() {
            let path = &one.settings.path;
            let name = format!("{}  {}", ContentKind::Image.icon(), shown_name(path, Some(ContentKind::Image)));
            let chip = theme::toggle(ui, at == textures.shown, name, path);
            if chip.clicked() {
                act = Some(Act::Show(at));
            }
            if chip.middle_clicked() {
                act = Some(Act::Close(path.clone()));
            }
        }
    });
    act
}

/// What can be done with it, and how it's shown: the copy, the channels, the zoom.
fn bar(ui: &mut egui::Ui, one: &mut OpenTexture) -> Option<Act> {
    let mut act = None;
    theme::panel_bar(ui, |ui| {
        if theme::icon_button(ui, icons::X, "Close").clicked() {
            act = Some(Act::Close(one.settings.path.clone()));
        }
        if theme::icon_button(ui, icons::MAGNIFYING_GLASS, "Show in Assets").clicked() {
            act = Some(Act::Reveal);
        }
        if theme::icon_button(ui, icons::DOWNLOAD_SIMPLE, "Reimport: read its file again, from where it was imported if it's still there").clicked() {
            act = Some(Act::Reimport);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            levels(ui, one);
            ui.separator();
            for (nth, (letter, hint)) in [("R", "Red"), ("G", "Green"), ("B", "Blue"), ("A", "Opacity: what's see-through shows the squares behind it")].into_iter().enumerate() {
                let hint = format!("{hint}. One channel alone is shown in grey");
                if switch(ui, one.channels[nth], letter, &hint).clicked() {
                    one.channels[nth] ^= true;
                }
            }
            ui.separator();
            let fit = shortcuts::with_keys(ui.ctx(), "Fit: as big as the tab has room for", Key::FocusSelected);
            if switch(ui, one.view.fit, egui::RichText::new(icons::CORNERS_OUT).size(15.0), &fit).clicked() {
                one.view = View::default();
            }
            let pixel = 1.0 / ui.ctx().pixels_per_point();
            let own = one.view.zoom == pixel && !one.view.fit;
            if switch(ui, own, "1:1", "Its own size: a pixel of it on a pixel of the screen").clicked() {
                one.view = View { fit: false, zoom: pixel, offset: egui::Vec2::ZERO };
            }
            let zoom = one.view.zoom * ui.ctx().pixels_per_point() * 100.0;
            ui.add_space(6.0);
            ui.label(egui::RichText::new(format!("{zoom:.0}%")).size(11.5).color(theme::TEXT_DIM)).on_hover_text("Of its own size: the wheel zooms, a drag moves it");
            ui.separator();
            ui.add(egui::Label::new(egui::RichText::new(&one.settings.path).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// One of the bar's switches: a button when it's off too, lit when it's on.
fn switch(ui: &mut egui::Ui, on: bool, text: impl Into<egui::RichText>, hint: &str) -> egui::Response {
    let colour = if on { egui::Color32::WHITE } else { theme::TEXT };
    let fill = if on { theme::SELECTED } else { ui.visuals().widgets.inactive.weak_bg_fill };
    ui.add(egui::Button::new(text.into().color(colour)).fill(fill)).on_hover_text(hint)
}

/// The dropdown of the copies there are: itself, and the smaller ones its settings make.
fn levels(ui: &mut egui::Ui, one: &mut OpenTexture) {
    let sizes = one.facts.as_ref().map(|facts| facts.levels.clone()).unwrap_or_default();
    let name = |level: usize| match sizes.get(level) {
        Some(size) if level == 0 => format!("Full Size  {} × {}", size.x, size.y),
        Some(size) => format!("Mipmap {level}  {} × {}", size.x, size.y),
        None => "Full Size".to_owned(),
    };
    let popup = ui.id().with("texture mipmap");
    let enabled = sizes.len() > 1;
    let hint = match enabled {
        true => "Which copy is shown: itself, or one of the smaller ones far away surfaces use, stretched to its size",
        false => "It has no smaller copies (Mipmaps in its settings)",
    };
    // As wide as its longest choice.
    let font = egui::TextStyle::Button.resolve(ui.style());
    let widest = (0..sizes.len().max(1)).map(|level| ui.fonts(|fonts| fonts.layout_no_wrap(name(level), font.clone(), theme::TEXT).size().x)).fold(0.0, f32::max);
    let width = widest + ui.spacing().button_padding.x * 2.0 + 24.0;
    ui.add_enabled_ui(enabled, |ui| {
        let button = dropdown_button(ui, popup, &name(one.level), theme::TEXT, width).on_hover_text(hint).on_disabled_hover_text(hint);
        dropdown_menu(ui, popup, &button, |ui| {
            ui.set_min_width(width);
            for level in 0..sizes.len() {
                if ui.radio(one.level == level, name(level)).clicked() {
                    one.level = level;
                    ui.memory_mut(|m| m.close_popup());
                }
            }
        });
    });
}

/// Its settings, what it is and what uses it.
fn rows(ui: &mut egui::Ui, one: &mut OpenTexture, search: &mut String, world: &mut World) {
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let project = world.get_resource::<ProjectSettings>().map(|project| project.rendering.clone()).unwrap_or_default();
    let readable = one.settings.unreadable.is_none();
    let path = one.settings.path.clone();
    let before = match &one.settings.now {
        ImportSettings::Texture(texture) => texture.clone(),
        _ => TextureImport::default(),
    };
    let mut texture = before.clone();
    ui.add_enabled_ui(readable, |ui| {
        ui.push_id(&path, |ui| {
            details::settings(ui, PANEL, search, &mut options, &Files::default(), &mut |panel: &mut Panel| {
                import_settings::texture_rows(panel, &mut texture, &project, &path);
                about(panel, one);
                used_by(panel, one);
                false
            })
        })
    });
    if texture != before {
        one.settings.now = ImportSettings::Texture(texture);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
}

/// Its sizes, copies and memory (Unreal's in its Details: Imported, Displayed, Max
/// In-Game, Resource Size, Number of Mips, Has Alpha Channel).
fn about(panel: &mut Panel, one: &OpenTexture) {
    let Some(facts) = &one.facts else { return };
    panel.section("About", "size pixels mipmaps memory file see-through alpha", |ui, _| {
        let line = |ui: &mut egui::Ui, name: &str, value: String, hint: &str| {
            ui.label(name).on_hover_text(hint);
            ui.add(egui::Label::new(egui::RichText::new(&value).color(theme::TEXT_DIM)).truncate()).on_hover_text(value);
            ui.end_row();
        };
        let size = |size: UVec2| format!("{} × {}", grouped(size.x as usize), grouped(size.y as usize));
        details::grid(ui, "about texture", |ui| {
            line(ui, "As Imported", size(facts.as_read), "Its size in its file");
            line(ui, "As Used", size(facts.size), "Its size in the game: after Largest Side");
            let copies = match facts.levels.len() - 1 {
                0 => "None".to_owned(),
                count => format!("{count}, down to {}", size(*facts.levels.last().unwrap_or(&UVec2::ONE))),
            };
            line(ui, "Mipmaps", copies, "Its smaller copies, each half as big: those surfaces far away use");
            line(ui, "Memory", bytes(facts.bytes), "What it takes on the graphics card, its mipmaps too");
            if let Some(disk) = one.disk {
                line(ui, "File", bytes(disk), "Its file's size");
            }
            line(ui, "Kind", kind(facts.format), "How its pixels are kept");
            let see_through = if facts.see_through { "Yes" } else { "No" };
            line(ui, "See-Through", see_through.to_owned(), "Whether some of its pixels aren't wholly opaque");
        });
    });
}

/// What its pixels are, in words.
fn kind(format: TextureFormat) -> String {
    match format {
        TextureFormat::Rgba8UnormSrgb => "Colours, 8 bits a channel".into(),
        TextureFormat::Rgba8Unorm => "Data, 8 bits a channel".into(),
        TextureFormat::Rg8Unorm => "Grey and opacity, 8 bits".into(),
        TextureFormat::R8Unorm => "Grey, 8 bits".into(),
        other => format!("{other:?}"),
    }
}

/// What used it as it was opened: levels, prefabs, models, data files, classes.
fn used_by(panel: &mut Panel, one: &OpenTexture) {
    panel.section("Used By", "used referenced levels models materials", |ui, _| {
        if one.used_by.is_empty() {
            ui.weak("Nothing uses it");
        }
        for (name, about) in &one.used_by {
            ui.add(egui::Label::new(name).truncate()).on_hover_text(about);
        }
    });
}

// ---------------------------------------------------------------------------
// The picture
// ---------------------------------------------------------------------------

/// Two squares of two greys, repeated behind what's see-through.
fn squares(world: &mut World) -> Option<(Handle<Image>, egui::TextureId)> {
    let [a, b] = theme::PICTURE_SQUARES.map(|grey| grey.to_array());
    let size = Extent3d { width: 2, height: 2, depth_or_array_layers: 1 };
    let mut image = Image::new(size, TextureDimension::D2, [a, b, b, a].concat(), TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    let repeat = ImageAddressMode::Repeat;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor { address_mode_u: repeat, address_mode_v: repeat, ..ImageSamplerDescriptor::nearest() });
    let image = world.get_resource_mut::<Assets<Image>>()?.add(image);
    let id = world.get_resource_mut::<EguiUserTextures>()?.add_image(image.clone());
    Some((image, id))
}

/// What egui draws of the `level`th copy of `image` with these `channels`; none for one
/// whose pixels can't be shown.
fn copy_of(image: &Image, level: usize, channels: Channels) -> Option<Image> {
    let (size, pixels) = level_pixels(image, level)?;
    Some(picture_of(size, pixels.into_owned(), channels))
}

fn picture_of(size: UVec2, mut pixels: Vec<u8>, channels: Channels) -> Image {
    show_channels(&mut pixels, channels);
    let size = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    let mut copy = Image::new(size, TextureDimension::D2, pixels, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    // (Kept here too: egui's drawing asks for it.) Always blocky, each pixel seen.
    copy.sampler = ImageSampler::nearest();
    copy
}

impl OpenTexture {
    /// Takes over what's known of it by now, and has its picture made again, on another
    /// thread, if what it's of changed: it's shown as it was until then. Gives the picture
    /// of before, to be forgotten.
    fn follow(&mut self, world: &mut World) -> Option<Picture> {
        if let Some(done) = self.making.as_mut().and_then(|making| block_on(future::poll_once(&mut making.task))) {
            let of = self.making.take().map(|making| making.of)?;
            let (facts, copy, level) = done;
            if let Some(facts) = facts {
                // (One chosen meanwhile stays chosen, if it's there.)
                self.level = self.level.min(facts.levels.len() - 1);
                (self.facts, self.prepared) = (Some(facts), Some(of.0));
            }
            self.unshowable = copy.is_none();
            let new = copy.and_then(|copy| {
                let image = world.get_resource_mut::<Assets<Image>>()?.add(copy);
                let id = world.get_resource_mut::<EguiUserTextures>()?.add_image(image.clone());
                // The copy it is: another chosen meanwhile is made next.
                Some(Picture { image, id, of: (of.0, level, of.2) })
            });
            return std::mem::replace(&mut self.picture, new);
        }
        let texture = self.texture.as_ref()?;
        let image = world.get_resource::<Assets<Image>>()?.get(texture)?;
        // Not until it's prepared, if it's from a file.
        let prepared = world.get_resource::<TextureFiles>().and_then(|files| files.of(texture));
        if prepared.is_none() && world.get_resource::<AssetServer>().is_some_and(|server| server.get_path(texture.id()).is_some()) {
            return None;
        }
        let times = prepared.map_or(0, |file| file.prepared);
        let (fresh, of) = (self.prepared == Some(times), (times, self.level, self.channels));
        let made = fresh && (self.unshowable || self.picture.as_ref().is_some_and(|picture| picture.of == of));
        if made || self.making.as_ref().is_some_and(|making| making.of == of) {
            return None;
        }
        // Copied here, worked on there: a big one takes a while.
        let (level, channels) = (self.level, self.channels);
        let task = match fresh {
            false => {
                let whole = image.clone();
                AsyncComputeTaskPool::get_or_init(default).spawn(async move {
                    let facts = TextureFacts::of(&whole, prepared);
                    let level = level.min(facts.levels.len() - 1);
                    let copy = copy_of(&whole, level, channels);
                    (Some(facts), copy, level)
                })
            }
            true => {
                let pixels = level_pixels(image, level).map(|(size, pixels)| (size, pixels.into_owned()));
                AsyncComputeTaskPool::get_or_init(default).spawn(async move { (None, pixels.map(|(size, pixels)| picture_of(size, pixels, channels)), level) })
            }
        };
        self.making = Some(Making { of, task });
        None
    }

    /// Draws it where `ui` has room, and takes the mouse and the keys there.
    fn draw(&mut self, ui: &mut egui::Ui, world: &World, squares: Option<egui::TextureId>, focused: bool) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::BG_THUMB);
        let failed = self.texture.as_ref().is_some_and(|texture| world.get_resource::<AssetServer>().and_then(|server| server.get_load_state(texture)).is_some_and(|state| state.is_failed()));
        let say = |text: &str| _ = painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), theme::TEXT_DIM);
        let Some(facts) = self.facts.clone().filter(|_| !failed) else {
            return say(if failed { "Its file can't be read" } else { "Reading…" });
        };
        let full = egui::vec2(facts.size.x as f32, facts.size.y as f32);
        let ppp = ui.ctx().pixels_per_point();
        self.mouse(ui, &response, full, ppp);
        if focused && !ui.ctx().wants_keyboard_input() && !game_has_keys(world) && shortcuts::keymap(ui.ctx()).consume(Key::FocusSelected, ui.ctx()) {
            self.view = View::default();
        }
        if self.view.fit {
            let fit = (rect.size() / full).min_elem();
            self.view.zoom = fit.clamp(ZOOMS.start() / ppp, ZOOMS.end() / ppp);
        }
        let picture = egui::Rect::from_center_size(rect.center() + self.view.offset, full * self.view.zoom);
        let shown = picture.intersect(rect);
        if let (true, Some(squares)) = (facts.see_through && self.channels[3] && shown.is_positive(), squares) {
            // Squares that stay with the picture as it moves.
            let uv = egui::Rect::from_min_max(((shown.min - picture.min) / SQUARE).to_pos2(), ((shown.max - picture.min) / SQUARE).to_pos2());
            painter.image(squares, shown, uv, egui::Color32::WHITE);
        }
        match &self.picture {
            Some(drawn) => drop(painter.image(drawn.id, picture, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE)),
            None if self.unshowable => say(&format!("Its pixels can't be shown here: {}", kind(facts.format))),
            None => say("Reading…"),
        }
        painter.rect_stroke(picture.expand(0.5), 0.0, egui::Stroke::new(1.0_f32, theme::TEXT_DIM.gamma_multiply(0.4)), egui::StrokeKind::Outside);
    }

    /// The wheel zooms where the mouse is, a drag with any button moves it.
    fn mouse(&mut self, ui: &egui::Ui, response: &egui::Response, full: egui::Vec2, ppp: f32) {
        let rect = response.rect;
        if response.drag_started() {
            self.dragging = true;
        }
        if self.dragging && ui.input(|i| i.pointer.any_down()) {
            self.view.offset += ui.input(|i| i.pointer.delta());
            self.view.fit &= ui.input(|i| i.pointer.delta()) == egui::Vec2::ZERO;
        } else {
            self.dragging = false;
        }
        let over = ui.input(|i| i.pointer.hover_pos()).filter(|at| rect.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        let (Some(at), true) = (over, wheel != 0.0) else { return };
        if self.view.fit {
            self.view.zoom = (rect.size() / full).min_elem();
        }
        let zoom = (self.view.zoom * 1.25f32.powf(wheel / 50.0)).clamp(ZOOMS.start() / ppp, ZOOMS.end() / ppp);
        // What's under the mouse stays there.
        let from_middle = at - rect.center();
        self.view.offset = from_middle - (from_middle - self.view.offset) * (zoom / self.view.zoom);
        (self.view.zoom, self.view.fit) = (zoom, false);
    }
}

/// Only the `channels` that are on: one alone in grey; opacity off, all opaque.
fn show_channels(pixels: &mut [u8], channels: Channels) {
    if channels == [true; 4] {
        return;
    }
    let alone = (channels.iter().filter(|on| **on).count() == 1).then(|| channels.iter().position(|on| *on)).flatten();
    for pixel in pixels.chunks_exact_mut(4) {
        match alone {
            Some(nth) => pixel.copy_from_slice(&[pixel[nth], pixel[nth], pixel[nth], 255]),
            None => {
                for nth in 0..3 {
                    pixel[nth] *= u8::from(channels[nth]);
                }
                pixel[3] = if channels[3] { pixel[3] } else { 255 };
            }
        }
    }
}

/// Whether the keys are the game's that plays, however the tab was clicked before: it has
/// the mouse.
fn game_has_keys(world: &World) -> bool {
    nos_engine::player::is_mouse_captured(world) && !nos_engine::detached_view::is_view_detached(world)
}

#[cfg(test)]
#[path = "texture_tab_tests.rs"]
mod tests;
