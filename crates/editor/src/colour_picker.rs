//! The colour picker of Details and World Settings, as Unreal 5.8's Color
//! Picker (`SColorPicker`, opened by a colour property's swatch): a colour
//! wheel (hue round it, saturation out from the middle) with a Saturation and
//! a Value bar beside it, the **Old** and **New** colours, the eyedropper,
//! R / G / B (/ A) and H / S / V as gradient sliders with number boxes, **Linear
//! Hex** and **Hex** (Unreal's Hex Linear and Hex sRGB), the saved colours of the
//! theme bar on top, and
//! **OK** / **Cancel**.
//!
//! What's chosen shows at once in the level (Unreal's live preview); Cancel
//! (or Esc) puts back the colour that was there, OK (or closing the window)
//! keeps it. While the picker is open the history sees the colour as it was
//! ([`PickedNow`], `history::take_snapshot`), so other edits meanwhile are
//! steps of their own, the pick is one undo step after OK and none after Cancel.
//!
//! It isn't modal, as Unreal's from Details isn't: a floating window over the
//! editor, which goes on working meanwhile (the viewport's camera, clicks in
//! the viewport, Outliner and Details, the shortcuts). Its keys are its own only
//! while typing in its boxes, and Esc while it has the focus or the mouse.
//! Ctrl+Z (and Redo, greyed out once the colour changed) cancels it first and
//! then undoes; saving keeps the colour first, as OK ([`ends_before`]), and
//! so does leaving the level by any way (New Level, Open Level, the Content
//! Browser, Exit, the window's X), so "Save the changes?" knows of the colour.
//!
//! The picker belongs to its row: it's ended in one place after the panels
//! ([`end_colour_picker`]), as Cancel, when its row isn't drawn (Details closed
//! or behind World Settings, the section folded or searched away), when Details
//! shows another object (another selected), and when Play starts or stops;
//! another level opened ends it with nothing put back. Another swatch clicked
//! keeps this one's colour (as OK) and opens its own.
//!
//! Colours are kept as the level keeps them: sRGB from 0 to 1 (Hex is that as
//! bytes, Linear Hex the same colour as linear light).

use std::path::PathBuf;

use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, ScreenshotCaptured},
};
use bevy_egui::{egui, EguiContexts};
use nos_engine::{
    level::{object_data, LevelObjectData},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{
    menu::MenuCommand,
    number_field,
    theme::{self, icons},
    ui::EditorState,
};

/// Width of the window's contents.
const WIDTH: f32 = 404.0;
const WHEEL: f32 = 150.0;
/// The Saturation and Value bars beside the wheel.
const BAR: f32 = 16.0;
/// A slider's gradient, and the number box after it.
const SLIDER: f32 = 104.0;
const BOX: f32 = 54.0;
/// A saved colour in the theme bar.
const SAVED: f32 = 18.0;
/// Most saved colours kept.
const MAX_SAVED: usize = 32;

/// How the pick ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    /// OK, or the window closed: the colour stays.
    Ok,
    /// Cancel or Esc: the colour from before.
    Cancel,
}

/// Whose colour is being picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Owner {
    /// Details, showing this object.
    Object(Entity),
    /// An asset tab's rows, told apart by this id (its tab, its file and the part of it
    /// shown: [`owned_by`]). Its colour is the tab's to write; it ends when the row isn't
    /// drawn (another file or part shown), keeping the colour, and Cancel puts the old
    /// one back in the row.
    Asset(egui::Id),
}

/// What Cancel puts back: the colour of the objects edited (the one Details
/// shows and the others selected, which take its changes), as it was when the
/// picker opened. Only the colour: what else was
/// changed meanwhile (moved with the gizmo, another field) stays.
#[derive(Clone, Debug)]
pub enum Restore {
    Objects(Vec<Picked>),
}

/// An object whose colour is being picked: as it was, and as the picker alone
/// has changed it (Cancel takes back the difference).
#[derive(Clone, Debug)]
pub struct Picked {
    pub entity: Entity,
    pub was: LevelObjectData,
    pub live: LevelObjectData,
}

impl Restore {
    /// The objects as they are when the picker opens.
    pub fn objects(objects: impl IntoIterator<Item = (Entity, LevelObjectData)>) -> Self {
        Restore::Objects(objects.into_iter().map(|(entity, was)| Picked { entity, live: was.clone(), was }).collect())
    }

    /// The picker changed Details' object from `before` to `after` (and the
    /// others selected as Details does): that's what Cancel takes back.
    pub fn took(&mut self, before: &LevelObjectData, after: &LevelObjectData, in_proportion: bool) {
        let Restore::Objects(objects) = self;
        for picked in objects {
            crate::details::copy_changes_to(&mut picked.live, before, after, in_proportion);
        }
    }

    /// `data`, `entity`'s now, as it would be without the pick: only the
    /// colour taken back, what else changed kept.
    pub fn without_pick(&self, entity: Entity, data: &mut LevelObjectData) {
        let Restore::Objects(objects) = self;
        if let Some(picked) = objects.iter().find(|p| p.entity == entity) {
            crate::details::copy_changes_to(data, &picked.live, &picked.was, false);
        }
    }

    pub fn apply(self, world: &mut World) {
        let Restore::Objects(objects) = &self;
        for entity in objects.iter().map(|p| p.entity) {
            let Some(now) = world.get_entity(entity).ok().and_then(object_data) else { continue };
            let mut back = now.clone();
            self.without_pick(entity, &mut back);
            if back != now {
                crate::details::set_object(world, entity, &back);
            }
        }
    }
}

/// The eyedropper (Unreal's "pick a colour from the screen").
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Dropper {
    #[default]
    Off,
    /// Waiting for a click: in the viewport's picture it samples the pixel,
    /// anywhere else (or Esc) turns it off.
    Armed,
    /// Clicked: the viewport's picture is being read.
    Sampling,
}

/// The picker while it's open (kept in egui's memory, as rows have no world).
#[derive(Clone, Debug)]
pub struct ColourPick {
    /// The swatch's own id (`swatch`).
    pub row: egui::Id,
    /// The colour when it opened, and the one chosen: sRGB and alpha.
    pub old: [f32; 4],
    pub new: [f32; 4],
    /// Hue (degrees), saturation and value of `new`, kept so a grey keeps its
    /// hue and a black its saturation while dragging.
    pub hsv: [f32; 3],
    /// The value has an alpha (shown as A, and in the hex values).
    pub alpha: bool,
    /// Set by the tab whose row opened it, right after drawing.
    pub owner: Option<Owner>,
    pub restore: Option<Restore>,
    /// Its row was drawn since [`end_colour_picker`] last looked.
    pub shown: bool,
    pub end: Option<End>,
    /// The window's top left corner.
    pub at: egui::Pos2,
    /// Where the window was last frame (clicks on it aren't eyedropper picks).
    pub window: egui::Rect,
    pub dropper: Dropper,
    /// Whether it was opened while playing (noted by [`end_colour_picker`] the
    /// frame it opens): Play starting or stopping ends it.
    pub playing: Option<bool>,
    /// The level it was opened in (`CurrentLevel::generation`, noted as
    /// `playing`): another level opened ends it, putting nothing back.
    pub level: Option<u32>,
    /// Its row set the colour this frame: the tab that drew it notes the
    /// change as the picker's ([`follow`]).
    pub wrote: bool,
    /// The window has the focus: opened, or last clicked (Unreal's picker is a
    /// window of its own, which has the keys until another is clicked).
    pub focused: bool,
    /// Esc is the picker's, at the end of last frame: it has the focus or the
    /// mouse, or its eyedropper is on, and no box is being typed in.
    pub escape: bool,

    /// A box of the window (hex, number) had the keys at the end of last frame:
    /// an Esc now is that box's (egui drops the focus before anything is drawn).
    typing: bool,
    /// The hex boxes' text while typing in them: Linear, sRGB.
    hex: [String; 2],
}

impl ColourPick {
    pub fn new(row: egui::Id, value: &[f32], alpha: bool, at: egui::Pos2) -> Self {
        let mut colour = [1.0; 4];
        for (to, from) in colour.iter_mut().zip(value.iter().take(if alpha { 4 } else { 3 })) {
            *to = from.clamp(0.0, 1.0);
        }
        Self {
            row,
            old: colour,
            new: colour,
            hsv: hsv_of(rgb(colour)),
            alpha,
            owner: None,
            restore: None,
            shown: true,
            end: None,
            at,
            window: egui::Rect::NOTHING,
            dropper: Dropper::Off,
            playing: None,
            level: None,
            wrote: false,
            focused: true,
            escape: true,
            typing: false,
            hex: default(),
        }
    }

    /// Sets the red, green and blue of the new colour; its hue stays where
    /// the colour is grey, its saturation where it's black.
    pub fn set_rgb(&mut self, colour: [f32; 3]) {
        let colour = colour.map(|c| c.clamp(0.0, 1.0));
        let mut hsv = hsv_of(colour);
        if hsv[2] == 0.0 {
            hsv[1] = self.hsv[1];
        }
        if hsv[1] == 0.0 || hsv[2] == 0.0 {
            hsv[0] = self.hsv[0];
        }
        self.hsv = hsv;
        self.new[..3].copy_from_slice(&colour);
    }

    /// Sets the new colour by hue (degrees), saturation and value.
    pub fn set_hsv(&mut self, hsv: [f32; 3]) {
        self.hsv = [hsv[0].rem_euclid(360.0), hsv[1].clamp(0.0, 1.0), hsv[2].clamp(0.0, 1.0)];
        self.new[..3].copy_from_slice(&rgb_of(self.hsv));
    }

    /// Takes a colour from a hex box or a saved colour: its alpha only where
    /// the value has one.
    pub fn set_colour(&mut self, colour: [f32; 4]) {
        self.set_rgb(rgb(colour));
        if self.alpha {
            self.new[3] = colour[3].clamp(0.0, 1.0);
        }
    }
}

// ---------------------------------------------------------------------------
// Colour maths
// ---------------------------------------------------------------------------

fn rgb(c: [f32; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]]
}

pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The colour as Unreal writes it, `RRGGBBAA`: as sRGB bytes, or `linear`.
pub fn hex(colour: [f32; 4], linear: bool) -> String {
    let [r, g, b, a] = colour;
    let space = |c: f32| if linear { srgb_to_linear(c) } else { c };
    format!("{:02X}{:02X}{:02X}{:02X}", byte(space(r)), byte(space(g)), byte(space(b)), byte(a))
}

/// A typed hex colour (`RRGGBB` or `RRGGBBAA`, a `#` before it or not), as sRGB
/// and alpha; `linear`: the bytes are linear light.
pub fn parse_hex(text: &str, linear: bool) -> Option<[f32; 4]> {
    let digits = text.trim().trim_start_matches('#');
    if !(digits.len() == 6 || digits.len() == 8) || !digits.is_ascii() {
        return None;
    }
    let mut colour = [1.0; 4];
    for (i, c) in colour.iter_mut().enumerate().take(digits.len() / 2) {
        let value = u8::from_str_radix(&digits[i * 2..i * 2 + 2], 16).ok()? as f32 / 255.0;
        *c = if linear && i < 3 { linear_to_srgb(value) } else { value };
    }
    Some(colour)
}

/// Hue in degrees, saturation and value.
pub fn hsv_of([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let spread = max - r.min(g).min(b);
    let hue = if spread == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / spread).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / spread + 2.0)
    } else {
        60.0 * ((r - g) / spread + 4.0)
    };
    [hue, if max == 0.0 { 0.0 } else { spread / max }, max]
}

pub fn rgb_of([h, s, v]: [f32; 3]) -> [f32; 3] {
    let chroma = v * s;
    let sector = h.rem_euclid(360.0) / 60.0;
    let x = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = v - chroma;
    [r + m, g + m, b + m]
}

/// An sRGB colour as egui draws it.
fn shown(c: [f32; 3]) -> egui::Color32 {
    egui::Color32::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]))
}

fn shown_alpha(c: [f32; 4]) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(byte(c[0]), byte(c[1]), byte(c[2]), byte(c[3]))
}

// ---------------------------------------------------------------------------
// The picker's state
// ---------------------------------------------------------------------------

fn key() -> egui::Id {
    egui::Id::new("colour picker")
}

fn open_request() -> egui::Id {
    egui::Id::new("open colour picker")
}

/// Where the viewport's picture was drawn last (`ui::ui_viewport`), for the eyedropper.
pub fn viewport_key() -> egui::Id {
    egui::Id::new("colour picker viewport picture")
}

/// The picker, if it's open.
pub fn current(ctx: &egui::Context) -> Option<ColourPick> {
    ctx.data(|d| d.get_temp::<Option<ColourPick>>(key())).flatten()
}

pub fn store(ctx: &egui::Context, pick: Option<ColourPick>) {
    ctx.data_mut(|d| d.insert_temp(key(), pick));
}

fn with<R>(ctx: &egui::Context, change: impl FnOnce(&mut Option<ColourPick>) -> R) -> R {
    ctx.data_mut(|d| change(d.get_temp_mut_or_default::<Option<ColourPick>>(key())))
}

/// Whether a colour is being picked (Details keeps its rows shown meanwhile:
/// `details_view`).
pub fn is_open(ctx: &egui::Context) -> bool {
    with(ctx, |pick| pick.is_some())
}

/// Opens the picker of the swatch called `id` the next time it's drawn, as a
/// click on it would (screenshots, `--properties-colour`).
pub fn open_of(ctx: &egui::Context, id: &str) {
    ctx.data_mut(|d| d.insert_temp(open_request(), id.to_owned()));
}

/// The colour a cancelled asset tab's picker had when it opened, for its row to take
/// back the next time it's drawn ([`Owner::Asset`]).
fn put_back() -> egui::Id {
    egui::Id::new("colour picker put back")
}

fn owner_key() -> egui::Id {
    egui::Id::new("colour picker rows' owner")
}

/// Draws an asset tab's rows: a picker their swatches open is `owner`'s
/// (`Owner::Asset`) from when it opens, and their ids are its own, so the same row of
/// another file or part is another. (Properties' are claimed after drawing: [`claim`].)
pub fn owned_by<R>(ui: &mut egui::Ui, owner: Owner, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.ctx().data_mut(|d| d.insert_temp(owner_key(), owner));
    let added = add(ui);
    ui.ctx().data_mut(|d| d.remove::<Owner>(owner_key()));
    added
}

/// Called by Details or World Settings right after drawing: if a row of theirs
/// opened the picker, it's theirs, and `restore` is what Cancel puts back.
pub fn claim(ctx: &egui::Context, owner: Owner, restore: impl FnOnce() -> Restore) {
    with(ctx, |pick| {
        if let Some(pick) = pick.as_mut().filter(|p| p.shown && p.owner.is_none()) {
            pick.owner = Some(owner);
            pick.restore = Some(restore());
        }
    });
}

// ---------------------------------------------------------------------------
// The swatch in a row
// ---------------------------------------------------------------------------

/// A colour row's value, as Unreal's: a swatch of the colour (an alpha shown
/// on its right half, over a checkerboard) that opens the picker when clicked.
/// While its picker is open it shows, and sets, the colour being picked. `id`
/// tells swatches apart (`"light_colour"`); `value` is sRGB (and alpha).
pub fn swatch(ui: &mut egui::Ui, id: &str, value: &mut [f32], alpha: bool) -> egui::Response {
    // The same row in Details' Favorites section has its own (`details_view`).
    let row = crate::details_view::scoped(ui.ctx(), egui::Id::new(("colour swatch", id)));
    // An asset tab's: the same row of another file or part is another.
    let owner = ui.ctx().data(|d| d.get_temp::<Owner>(owner_key()));
    let row = match owner {
        Some(Owner::Asset(scope)) => row.with(scope),
        _ => row,
    };
    let count = if alpha { 4 } else { 3 }.min(value.len());
    let back = ui.ctx().data_mut(|d| {
        let back = d.get_temp::<(egui::Id, [f32; 4])>(put_back()).filter(|(of, _)| *of == row)?;
        d.remove::<(egui::Id, [f32; 4])>(put_back());
        Some(back.1)
    });
    if let Some(old) = back {
        value[..count].copy_from_slice(&old[..count]);
    }
    let live = with(ui.ctx(), |pick| {
        pick.as_mut().filter(|p| p.row == row).map(|p| {
            p.shown = true;
            if value[..count] != p.new[..count] {
                p.wrote = true;
            }
            p.new
        })
    });
    if let Some(new) = live {
        value[..count].copy_from_slice(&new[..count]);
    }
    let width = (theme::width_left(ui) - 24.0).clamp(48.0, 3.0 * 70.0 + 6.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ui.spacing().interact_size.y), egui::Sense::hover());
    let response = ui.interact(rect, row, egui::Sense::click());
    let mut colour = [1.0; 4];
    colour[..count].copy_from_slice(&value[..count]);
    paint_swatch(ui.painter(), rect, colour, alpha, ui.is_enabled());
    if live.is_some() {
        ui.painter().rect_stroke(rect, 2.0_f32, egui::Stroke::new(1.0_f32, theme::ACCENT), egui::StrokeKind::Outside);
    } else if response.hovered() && ui.is_enabled() {
        ui.painter().rect_stroke(rect, 2.0_f32, egui::Stroke::new(1.0_f32, theme::TEXT_DIM), egui::StrokeKind::Outside);
    }
    // Not while being measured (a grid's first, unseen pass) or greyed out.
    let can_open = ui.is_enabled() && !ui.is_sizing_pass() && live.is_none();
    let asked = can_open
        && ui.ctx().data_mut(|d| {
            let asked = d.get_temp::<String>(open_request()).is_some_and(|r| r == id);
            if asked {
                d.remove::<String>(open_request());
            }
            asked
        });
    if (response.clicked() || asked) && can_open {
        let at = rect.left_bottom() + egui::vec2(0.0, 4.0);
        // Another row's picker open: it keeps its colour (as OK) and ends, and
        // this one opens next frame, so the history sees each pick on its own.
        let waits = with(ui.ctx(), |pick| match pick {
            Some(other) => {
                other.end = Some(End::Ok);
                true
            }
            None => {
                *pick = Some(ColourPick { owner, ..ColourPick::new(row, value, alpha, at) });
                false
            }
        });
        if waits {
            open_of(ui.ctx(), id);
        }
    }
    response
}

/// A colour block; with `alpha`, its right half shows the alpha over a
/// checkerboard (Unreal's colour block).
fn paint_swatch(painter: &egui::Painter, rect: egui::Rect, colour: [f32; 4], alpha: bool, enabled: bool) {
    let dim = |c: egui::Color32| if enabled { c } else { c.gamma_multiply(0.45) };
    painter.rect_filled(rect, 2.0, dim(shown(rgb(colour))));
    if alpha {
        let right = egui::Rect::from_min_max(egui::pos2(rect.center().x, rect.top()), rect.max);
        checkerboard(painter, right);
        painter.rect_filled(right, egui::CornerRadius { ne: 2, se: 2, ..default() }, dim(shown_alpha(colour)));
    }
}

fn checkerboard(painter: &egui::Painter, rect: egui::Rect) {
    const CELL: f32 = 5.0;
    painter.rect_filled(rect, 0.0, theme::CHECKER[0]);
    let (columns, rows) = ((rect.width() / CELL).ceil() as i32, (rect.height() / CELL).ceil() as i32);
    for y in 0..rows {
        for x in (y % 2..columns).step_by(2) {
            let min = rect.min + egui::vec2(x as f32 * CELL, y as f32 * CELL);
            let cell = egui::Rect::from_min_size(min, egui::vec2(CELL, CELL)).intersect(rect);
            painter.rect_filled(cell, 0.0, theme::CHECKER[1]);
        }
    }
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

/// The colours saved in the theme bar (Unreal's Themes), kept for the project
/// in the editor's own folder (`.editor/ColourThemes.ron`).
#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedColours {
    pub colours: Vec<[f32; 4]>,
}

impl SavedColours {
    fn file() -> PathBuf {
        crate::ui::editor_dir().join("ColourThemes.ron")
    }

    /// The saved colours (none in a screenshot run, which keeps nothing).
    pub fn load() -> Self {
        if crate::layout::is_screenshot_run() {
            return default();
        }
        std::fs::read_to_string(Self::file()).ok().and_then(|text| ron::from_str(&text).ok()).unwrap_or_default()
    }

    /// Adds a colour at the end, or at `at`; the oldest go past the most kept.
    pub fn add(&mut self, colour: [f32; 4], at: Option<usize>) {
        let at = at.unwrap_or(self.colours.len()).min(self.colours.len());
        self.colours.insert(at, colour);
        self.colours.truncate(MAX_SAVED);
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.colours.len() {
            self.colours.remove(index);
        }
    }
}

/// Writes the saved colours when they change (not in screenshot runs).
pub fn save_colours(saved: Res<SavedColours>) {
    if !saved.is_changed() || saved.is_added() || crate::layout::is_screenshot_run() {
        return;
    }
    let Ok(text) = ron::ser::to_string_pretty(&*saved, default()) else { return };
    let _ = std::fs::create_dir_all(crate::ui::editor_dir());
    if let Err(e) = std::fs::write(SavedColours::file(), text) {
        warn!("Can't keep the saved colours: {e}");
    }
}

/// A colour dragged to or from the theme bar: from the saved colours (its
/// place), or the Old / New swatch.
#[derive(Clone, Copy, Debug)]
struct Dragged {
    colour: [f32; 4],
    saved: Option<usize>,
}

/// The pixel the eyedropper read, given to the picker next frame.
#[derive(Resource, Default)]
pub struct ColourSample(pub Option<[f32; 3]>);

/// Draws the picker, if it's open; before the panels, so its row shows what's
/// chosen in the same frame. The eyedropper's click in the viewport reads that
/// pixel of its picture.
pub fn ui_colour_picker(
    mut contexts: EguiContexts,
    mut saved: ResMut<SavedColours>,
    mut sample: ResMut<ColourSample>,
    target: Res<NosRenderTarget>,
    mut commands: Commands,
) {
    let Some(ctx) = contexts.try_ctx_mut() else { return };
    let viewport = ctx.data_mut(|d| {
        let rect = d.get_temp::<egui::Rect>(viewport_key());
        d.remove::<egui::Rect>(viewport_key());
        rect
    });
    let Some(mut pick) = current(ctx) else {
        sample.0 = None;
        return;
    };
    if let Some(colour) = sample.0.take().filter(|_| pick.dropper == Dropper::Sampling) {
        pick.set_rgb(colour);
        pick.dropper = Dropper::Off;
    }
    let mut colours = saved.clone();
    let clicked = window(ctx, &mut pick, &mut colours, viewport);
    saved.set_if_neq(colours);
    if let Some(uv) = clicked {
        commands.spawn(Screenshot::image(target.screen.clone())).observe(
            move |captured: Trigger<ScreenshotCaptured>, mut sample: ResMut<ColourSample>| {
                let image = &captured.event().0;
                let size = image.size();
                let x = ((uv.x * size.x as f32) as u32).min(size.x.saturating_sub(1));
                let y = ((uv.y * size.y as f32) as u32).min(size.y.saturating_sub(1));
                sample.0 = image.get_color_at(x, y).ok().map(|c| {
                    let c = c.to_srgba();
                    [c.red, c.green, c.blue]
                });
            },
        );
    }
    store(ctx, Some(pick));
}

/// The window, for `pick`; gives where in the viewport's picture (0 to 1 across
/// and down) the eyedropper clicked, to be read.
pub fn window(ctx: &egui::Context, pick: &mut ColourPick, saved: &mut SavedColours, viewport: Option<egui::Rect>) -> Option<egui::Vec2> {
    let typing = pick.typing || ctx.wants_keyboard_input();
    // The focus goes with the last click: on the window, or elsewhere.
    if let Some(at) = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.press_origin()).flatten()) {
        pick.focused = pick.window.contains(at);
    }
    let hovered = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|at| pick.window.contains(at));
    let escape = || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let dropping = pick.dropper == Dropper::Armed;
    let mut sample = None;
    if dropping {
        if escape() {
            pick.dropper = Dropper::Off;
        }
        let click = ctx.input(|i| i.pointer.primary_clicked().then(|| i.pointer.interact_pos()).flatten());
        if let Some(at) = click.filter(|at| !pick.window.contains(*at)) {
            match viewport.filter(|picture| picture.contains(at)) {
                Some(picture) => {
                    sample = Some((at - picture.min) / picture.size());
                    pick.dropper = Dropper::Sampling;
                }
                None => pick.dropper = Dropper::Off,
            }
        }
    } else if !typing && (pick.focused || hovered) && escape() {
        pick.end = Some(End::Cancel);
    }
    let id = egui::Id::new("colour picker window");
    if pick.dropper == Dropper::Armed {
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        // The eyedropper's click is its own: nothing under it (a row of the
        // Outliner, an object in the viewport) takes it too: an area over the
        // docked panels (on their layer), under the window.
        let screen = ctx.screen_rect();
        egui::Area::new(id.with("eyedropper"))
            .order(egui::Order::Background)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| ui.allocate_rect(screen, egui::Sense::click_and_drag()));
    }

    // A floating window, as Unreal's: not modal, the editor goes on working.
    let shown = egui::Area::new(id)
        .kind(egui::UiKind::Window)
        .order(egui::Order::Middle)
        .sense(egui::Sense::hover())
        .interactable(true)
        .constrain(true)
        .fixed_pos(pick.at)
        .show(ctx, |ui| {
            egui::Frame::window(&ctx.style()).inner_margin(10).show(ui, |ui| {
                ui.set_width(WIDTH);
                contents(ui, pick, saved, dropping)
            });
        });
    // Any other click on the window turns the eyedropper off.
    let clicked_on_it = ctx.input(|i| i.pointer.primary_clicked() && i.pointer.interact_pos().is_some_and(|at| shown.response.rect.contains(at)));
    if dropping && clicked_on_it && pick.dropper == Dropper::Armed {
        pick.dropper = Dropper::Off;
    }
    pick.window = shown.response.rect;
    pick.at = shown.response.rect.min;
    pick.typing = ctx.wants_keyboard_input();
    let hovered = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|at| pick.window.contains(at));
    pick.escape = !pick.typing && (pick.dropper != Dropper::Off || pick.focused || hovered);
    sample
}

/// Whether the picker's eyedropper waits for a click (or is reading one): the
/// viewport neither selects nor drags meanwhile.
pub fn dropper_on(ctx: &egui::Context) -> bool {
    with(ctx, |pick| pick.as_ref().is_some_and(|p| p.dropper != Dropper::Off))
}

fn contents(ui: &mut egui::Ui, pick: &mut ColourPick, saved: &mut SavedColours, dropping: bool) {
    // Title bar: dragged to move the window; its X closes it, keeping the colour.
    let (bar, _) = ui.allocate_exact_size(egui::vec2(WIDTH, 22.0), egui::Sense::hover());
    let drag = ui.interact(bar, egui::Id::new("colour picker title"), egui::Sense::drag());
    pick.at += drag.drag_delta();
    ui.painter().text(bar.left_center(), egui::Align2::LEFT_CENTER, "Colour Picker", theme::bold(13.5), theme::TEXT);
    let close = egui::Rect::from_center_size(bar.right_center() - egui::vec2(10.0, 0.0), egui::vec2(22.0, 22.0));
    let x = egui::Button::new(egui::RichText::new(icons::X).size(16.0)).frame(false);
    if ui.put(close, x).on_hover_text("Close (keeps the colour, as OK)").clicked() {
        pick.end = Some(End::Ok);
    }
    ui.add_space(4.0);
    theme_bar(ui, pick, saved);
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        wheel(ui, pick);
        let [h, s, v] = pick.hsv;
        let saturation = vertical_bar(ui, "saturation", s, "Saturation", |t| shown(rgb_of([h, t, v.max(0.15)])));
        if let Some(s) = saturation {
            pick.set_hsv([h, s, v]);
        }
        let value = vertical_bar(ui, "value", v, "Value", |t| shown(rgb_of([h, s, t])));
        if let Some(v) = value {
            pick.set_hsv([h, s, v]);
        }
        ui.add_space(6.0);
        ui.vertical(|ui| {
            old_and_new(ui, pick);
            ui.add_space(6.0);
            let lit = pick.dropper != Dropper::Off;
            let text = egui::RichText::new(icons::EYEDROPPER).size(16.0).color(if lit { theme::ACCENT } else { theme::TEXT });
            let button = ui
                .add(egui::Button::new(text).selected(lit).min_size(egui::vec2(28.0, 24.0)))
                .on_hover_text("Eyedropper: click in the viewport to take the colour of that pixel (Esc to stop)");
            if button.clicked() {
                pick.dropper = if dropping { Dropper::Off } else { Dropper::Armed };
            }
        });
    });
    ui.add_space(8.0);

    // R G B (A) on the left, H S V on the right, as Unreal's.
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            let [r, g, b, a] = pick.new;
            let mut colour = [r, g, b];
            let mut changed = false;
            changed |= channel(ui, "R", "Red", &mut colour[0], 1.0, |t| shown([t, g, b]));
            changed |= channel(ui, "G", "Green", &mut colour[1], 1.0, |t| shown([r, t, b]));
            changed |= channel(ui, "B", "Blue", &mut colour[2], 1.0, |t| shown([r, g, t]));
            if changed {
                pick.set_rgb(colour);
            }
            if pick.alpha {
                let mut alpha = a;
                if channel(ui, "A", "Alpha", &mut alpha, 1.0, |t| shown_alpha([r, g, b, t])) {
                    pick.new[3] = alpha.clamp(0.0, 1.0);
                }
            }
        });
        ui.add_space(10.0);
        ui.vertical(|ui| {
            let [h, s, v] = pick.hsv;
            let mut hsv = pick.hsv;
            let mut changed = false;
            changed |= channel(ui, "H", "Hue", &mut hsv[0], 360.0, |t| shown(rgb_of([t * 360.0, 1.0, 1.0])));
            changed |= channel(ui, "S", "Saturation", &mut hsv[1], 1.0, |t| shown(rgb_of([h, t, v])));
            changed |= channel(ui, "V", "Value", &mut hsv[2], 1.0, |t| shown(rgb_of([h, s, t])));
            if changed {
                pick.set_hsv(hsv);
            }
        });
    });
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        hex_box(ui, pick, 0, "Linear Hex", "The colour as linear light, RRGGBBAA, as shaders see it");
        ui.add_space(10.0);
        hex_box(ui, pick, 1, "Hex", "The colour as image editors write it (sRGB), RRGGBBAA");
    });
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let button = |text| egui::Button::new(text).min_size(egui::vec2(76.0, 24.0));
        if ui.add(button("Cancel")).clicked() {
            pick.end = Some(End::Cancel);
        }
        if ui.add(button("OK")).clicked() {
            pick.end = Some(End::Ok);
        }
    });
}

/// The saved colours (Unreal's theme bar): drag the Old or New colour onto it
/// to save it, double-click a saved one to use it, drag one onto the bin to
/// take it out.
fn theme_bar(ui: &mut egui::Ui, pick: &mut ColourPick, saved: &mut SavedColours) {
    let frame = egui::Frame::new().fill(theme::BG_DARKEST).inner_margin(4).corner_radius(3);
    ui.horizontal(|ui| {
        let (_, dropped) = ui.dnd_drop_zone::<Dragged, _>(frame, |ui| {
            ui.set_width(WIDTH - 46.0);
            ui.set_min_height(SAVED);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                if saved.colours.is_empty() {
                    ui.weak("Drag a colour here to keep it");
                }
                for (index, colour) in saved.colours.clone().into_iter().enumerate() {
                    let id = egui::Id::new(("saved colour", index));
                    let dragged = Dragged { colour, saved: Some(index) };
                    ui.dnd_drag_source(id, dragged, |ui| {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(SAVED, SAVED), egui::Sense::hover());
                        let use_it = ui.interact(rect, id.with("use"), egui::Sense::click());
                        paint_swatch(ui.painter(), rect, colour, colour[3] < 1.0, true);
                        let words = format!("{}\nHex {}\nDouble-click to use it", describe(colour), hex(colour, false));
                        if use_it.on_hover_text(words).double_clicked() {
                            pick.set_colour(colour);
                        }
                    });
                }
            });
        });
        if let Some(dragged) = dropped.filter(|d| d.saved.is_none()) {
            saved.add(dragged.colour, None);
        }
        let (_, binned) = ui.dnd_drop_zone::<Dragged, _>(egui::Frame::new().inner_margin(2), |ui| {
            ui.label(egui::RichText::new(icons::TRASH).size(16.0).color(theme::TEXT_DIM))
                .on_hover_text("Drag a saved colour here to delete it");
        });
        if let Some(index) = binned.and_then(|d| d.saved) {
            saved.remove(index);
        }
    });
}

/// `R=1.000 G=0.500 B=0.000 A=1.000`, as a saved colour's tooltip says it.
fn describe(c: [f32; 4]) -> String {
    format!("R={:.3} G={:.3} B={:.3} A={:.3}", c[0], c[1], c[2], c[3])
}

/// The colour wheel: hue round it, saturation from the middle out.
fn wheel(ui: &mut egui::Ui, pick: &mut ColourPick) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(WHEEL, WHEEL), egui::Sense::hover());
    let response = ui.interact(rect, egui::Id::new("colour picker wheel"), egui::Sense::click_and_drag());
    let (middle, radius) = (rect.center(), WHEEL / 2.0);
    if let Some(at) = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on() || response.clicked()) {
        let d = at - middle;
        let hue = d.y.atan2(d.x).to_degrees().rem_euclid(360.0);
        pick.set_hsv([hue, (d.length() / radius).min(1.0), pick.hsv[2]]);
    }
    const RINGS: usize = 10;
    const STEPS: usize = 72;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(middle, egui::Color32::WHITE);
    for ring in 1..=RINGS {
        let s = ring as f32 / RINGS as f32;
        for step in 0..STEPS {
            let angle = step as f32 / STEPS as f32 * std::f32::consts::TAU;
            let at = middle + radius * s * egui::vec2(angle.cos(), angle.sin());
            mesh.colored_vertex(at, shown(rgb_of([angle.to_degrees(), s, 1.0])));
        }
    }
    let vertex = |ring: usize, step: usize| (1 + (ring - 1) * STEPS + step % STEPS) as u32;
    for step in 0..STEPS {
        mesh.add_triangle(0, vertex(1, step), vertex(1, step + 1));
        for ring in 2..=RINGS {
            let (a, b) = (vertex(ring - 1, step), vertex(ring - 1, step + 1));
            let (c, d) = (vertex(ring, step), vertex(ring, step + 1));
            mesh.add_triangle(a, c, d);
            mesh.add_triangle(a, d, b);
        }
    }
    ui.painter().add(mesh);
    let [h, s, _] = pick.hsv;
    let angle = h.to_radians();
    let marker = middle + radius * s * egui::vec2(angle.cos(), angle.sin());
    ui.painter().circle_stroke(marker, 4.5_f32, egui::Stroke::new(2.0_f32, egui::Color32::BLACK));
    ui.painter().circle_stroke(marker, 3.0_f32, egui::Stroke::new(1.5_f32, egui::Color32::WHITE));
}

/// A vertical gradient bar beside the wheel, 1 at the top; gives the value
/// clicked or dragged to.
fn vertical_bar(ui: &mut egui::Ui, name: &str, value: f32, hint: &str, colour_at: impl Fn(f32) -> egui::Color32) -> Option<f32> {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(BAR, WHEEL), egui::Sense::hover());
    let response = ui.interact(rect, egui::Id::new(("colour picker bar", name)), egui::Sense::click_and_drag()).on_hover_text(hint);
    gradient(ui.painter(), rect, true, &colour_at);
    let y = rect.bottom() - value.clamp(0.0, 1.0) * rect.height();
    marker(ui.painter(), egui::Rect::from_x_y_ranges(rect.x_range().expand(2.0), (y - 1.5)..=(y + 1.5)));
    let at = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on() || response.clicked())?;
    Some(((rect.bottom() - at.y) / rect.height()).clamp(0.0, 1.0))
}

/// A channel as Unreal's colour spin boxes: its letter, a gradient of what it
/// gives (clicked or dragged), and its number (dragged or typed). `max` is the
/// top of its range (1, or 360 for hue). Gives true if it changed.
fn channel(ui: &mut egui::Ui, letter: &str, name: &str, value: &mut f32, max: f32, colour_at: impl Fn(f32) -> egui::Color32) -> bool {
    let before = *value;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let height = ui.spacing().interact_size.y;
        ui.add_sized([12.0, height], egui::Label::new(letter)).on_hover_text(name);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(SLIDER, height - 4.0), egui::Sense::hover());
        let response = ui.interact(rect, egui::Id::new(("colour picker slider", name)), egui::Sense::click_and_drag()).on_hover_text(name);
        if letter == "A" {
            checkerboard(ui.painter(), rect);
        }
        gradient(ui.painter(), rect, false, &colour_at);
        let x = rect.left() + (*value / max).clamp(0.0, 1.0) * rect.width();
        marker(ui.painter(), egui::Rect::from_x_y_ranges((x - 1.5)..=(x + 1.5), rect.y_range().expand(2.0)));
        if let Some(at) = response.interact_pointer_pos().filter(|_| response.is_pointer_button_down_on() || response.clicked()) {
            *value = ((at.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * max;
        }
        let speed = if max > 1.0 { 1.0 } else { 0.005 };
        ui.push_id(name, |ui| {
            ui.add_sized([BOX, height], number_field::number(ui, value, speed, 0.0..=max, "").max_decimals(if max > 1.0 { 1 } else { 3 }));
        });
    });
    *value != before
}

/// A gradient from `colour_at(0)` to `colour_at(1)`: left to right, or bottom to top.
fn gradient(painter: &egui::Painter, rect: egui::Rect, vertical: bool, colour_at: &dyn Fn(f32) -> egui::Color32) {
    const STEPS: u32 = 24;
    let mut mesh = egui::Mesh::default();
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let colour = colour_at(t);
        let (a, b) = if vertical {
            let y = rect.bottom() - t * rect.height();
            (egui::pos2(rect.left(), y), egui::pos2(rect.right(), y))
        } else {
            let x = rect.left() + t * rect.width();
            (egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom()))
        };
        mesh.colored_vertex(a, colour);
        mesh.colored_vertex(b, colour);
        if i > 0 {
            let k = 2 * i;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k + 1, k);
        }
    }
    painter.add(mesh);
}

/// Where a bar or slider is: a white line edged in black.
fn marker(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect(rect, 1.0_f32, egui::Color32::WHITE, egui::Stroke::new(1.0_f32, egui::Color32::BLACK), egui::StrokeKind::Outside);
}

/// The Old and New colours, each dragged onto the theme bar to save it.
fn old_and_new(ui: &mut egui::Ui, pick: &ColourPick) {
    for (name, colour, hint) in [
        ("Old", pick.old, "The colour before: Cancel goes back to it"),
        ("New", pick.new, "The colour chosen. Drag it to the bar above to save it"),
    ] {
        ui.horizontal(|ui| {
            ui.add_sized([28.0, 30.0], egui::Label::new(egui::RichText::new(name).color(theme::TEXT_DIM)));
            let id = egui::Id::new(("colour picker swatch", name));
            ui.dnd_drag_source(id, Dragged { colour, saved: None }, |ui| {
                let (rect, response) = ui.allocate_exact_size(egui::vec2(84.0, 30.0), egui::Sense::hover());
                paint_swatch(ui.painter(), rect, colour, pick.alpha, true);
                response.on_hover_text(hint);
            });
        });
    }
}

/// Linear Hex (`which` 0) or Hex (sRGB, 1): shows the colour, takes a typed one
/// on Enter or when left; Esc, or anything that isn't a colour, goes back.
fn hex_box(ui: &mut egui::Ui, pick: &mut ColourPick, which: usize, label: &str, hint: &str) {
    let linear = which == 0;
    ui.label(label).on_hover_text(hint);
    let id = egui::Id::new(("colour picker hex", which));
    let typing = ui.memory(|m| m.has_focus(id));
    if !typing {
        pick.hex[which] = hex(pick.new, linear);
    }
    let edit = egui::TextEdit::singleline(&mut pick.hex[which]).id(id).desired_width(84.0).font(egui::TextStyle::Monospace);
    let response = ui.add(edit).on_hover_text(hint);
    if response.lost_focus() {
        let kept = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if let Some(colour) = parse_hex(&pick.hex[which], linear).filter(|_| !kept) {
            pick.set_colour(colour);
        }
        pick.hex[which] = hex(pick.new, linear);
    }
}

// ---------------------------------------------------------------------------
// Ending it
// ---------------------------------------------------------------------------

/// The picker as the editor's keys and commands see it, noted after the
/// panels for the next frame (`EditorState::colour_picker`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub open: bool,
    /// Esc is the picker's (Cancel, or the eyedropper off), not Unselect All
    /// or Stop.
    pub escape: bool,
    /// A command that waits for the picker to end first ([`ends_before`]),
    /// and how it ends it.
    pub then: Option<(End, MenuCommand)>,
    /// The pick has changed the colour: Redo waits (in Unreal the change
    /// would already have emptied the redo list).
    pub changed: bool,
}

/// What the open picker would put back, for the history to see the level as
/// it would be without the pick (`history::take_snapshot`): another edit made
/// meanwhile is a step of its own, without the colour being picked. Set after
/// the panels ([`end_colour_picker`]).
#[derive(Resource, Clone, Debug, Default)]
pub struct PickedNow(pub Option<Restore>);

/// How `command`, run while the picker is open, ends it first: Undo and Redo
/// cancel it (Ctrl+Z first takes back the colour being picked, then undoes as
/// ever); saving keeps it, as OK, so what's saved has the colour and the pick
/// is an undo step of its own (Unreal saves the colour the picker shows), and so
/// does Keep Changes.
/// Others leave it open. (New Level and Exit, as every way of leaving the
/// level, end it as OK through `EditorState::leaving`: [`end_now`].)
pub fn ends_before(command: MenuCommand) -> Option<End> {
    use MenuCommand::*;
    match command {
        Undo | Redo => Some(End::Cancel),
        SaveLevel | SaveLevelAs | SaveAll | KeepChanges => Some(End::Ok),
        _ => None,
    }
}

/// After the panels, the one place the picker ends: on OK or Cancel (and Esc,
/// the window's X, another swatch), before a command that ends it first
/// ([`ends_before`], which runs right after), and as Cancel when its row wasn't
/// drawn this frame, when Details shows another object than the one it was
/// opened for, or when Play starts or stops (or is about to), so it's never
/// left open unseen or applied later. Opened while playing (Details edits
/// what's playing), it stays until Play stops; stopped already (by its key, before
/// the panels: `keep::end_half_done_edits`), nothing is put back, as with another
/// level opened.
pub fn end_colour_picker(
    mut contexts: EguiContexts,
    mut state: ResMut<EditorState>,
    mode: Res<State<EngineMode>>,
    next: Res<NextState<EngineMode>>,
    level: Res<CurrentLevel>,
    mut picked: ResMut<PickedNow>,
    mut commands: Commands,
) {
    let Some(ctx) = contexts.try_ctx_mut() else { return };
    let playing = *mode.get() == EngineMode::Playing;
    let after = match *next {
        NextState::Pending(next) => next == EngineMode::Playing,
        NextState::Unchanged => playing,
    };
    let then = if state.colour_picker.then.is_some() { state.colour_picker.then.take() } else { None };
    let leaving = state.leaving.is_some();
    let (status, ended) = end_now(ctx, then, leaving, state.selected.main(), [playing, after], level.generation);
    if state.colour_picker != status {
        state.colour_picker = status;
    }
    let now = current(ctx).and_then(|p| p.restore);
    if now.is_some() || picked.0.is_some() {
        picked.0 = now;
    }
    if let Some(ended) = ended {
        commands.queue(move |world: &mut World| ended.apply(world));
    }
}

/// What's left to do once the picker has ended: put back what it changed
/// (cancelled), then run the command that waited for it.
pub struct Ended {
    pub restore: Option<Restore>,
    pub then: Option<MenuCommand>,
}

impl Ended {
    pub fn apply(self, world: &mut World) {
        if let Some(restore) = self.restore {
            restore.apply(world);
        }
        if let Some(command) = self.then {
            crate::menu::run(world, command);
        }
    }
}

/// [`end_colour_picker`] on the picker kept in `ctx`: `then`, a command
/// waiting for it to end, and how it ends it; `leaving`, the level is being
/// left (by any way: `EditorState::leaving`), which keeps the colour as OK so
/// the history has it before "Save the changes?" is asked; the rest as
/// [`end_if_done`]. Gives what the editor's keys see next frame, and what's
/// left to do.
pub fn end_now(
    ctx: &egui::Context,
    then: Option<(End, MenuCommand)>,
    leaving: bool,
    main: Option<Entity>,
    playing: [bool; 2],
    level: u32,
) -> (Status, Option<Ended>) {
    // A colour to put back that its row didn't take (not drawn since): left, so it
    // never lands on a row drawn later.
    ctx.data_mut(|d| d.remove::<(egui::Id, [f32; 4])>(put_back()));
    let mut pick = current(ctx);
    if let Some(on) = pick.as_mut().filter(|p| leaving && p.end.is_none()) {
        on.end = Some(End::Ok);
    }
    let then = then.map(|(end, command)| {
        if let Some(on) = pick.as_mut() {
            on.end = Some(end);
        }
        command
    });
    // An asset tab's, cancelled: its row takes the old colour back.
    let asset = pick.as_ref().filter(|p| matches!(p.owner, Some(Owner::Asset(_))) && p.end == Some(End::Cancel)).map(|p| (p.row, p.old));
    let restore = if pick.is_some() { end_if_done(&mut pick, main, playing, level) } else { None };
    if let Some((row, old)) = asset {
        ctx.data_mut(|d| d.insert_temp(put_back(), (row, old)));
    }
    if let Some(on) = pick.as_mut() {
        on.wrote = false;
    }
    let status = Status {
        open: pick.is_some(),
        escape: pick.as_ref().is_some_and(|p| p.escape),
        then: None,
        changed: pick.as_ref().is_some_and(|p| p.new != p.old),
    };
    store(ctx, pick);
    let ended = (restore.is_some() || then.is_some()).then_some(Ended { restore, then });
    (status, ended)
}

/// [`end_colour_picker`]'s rules; `playing`: whether Play is on now, and once
/// a change of mode waiting to happen has; `level`: the level's generation.
/// Gives what to put back if it was cancelled.
pub fn end_if_done(pick: &mut Option<ColourPick>, main: Option<Entity>, playing: [bool; 2], level: u32) -> Option<Restore> {
    let on = pick.as_mut()?;
    let opened_playing = *on.playing.get_or_insert(playing[0]);
    if *on.level.get_or_insert(level) != level {
        *pick = None;
        return None;
    }
    if opened_playing && !playing[0] {
        // Play has stopped: the colour was of what played, the level has its own.
        *pick = None;
        return None;
    }
    let same_mode = playing.iter().all(|now| *now == opened_playing);
    let owned = match on.owner {
        Some(Owner::Object(entity)) => main == Some(entity),
        Some(Owner::Asset(_)) => true,
        None => false,
    };
    if !same_mode || !owned || !on.shown || on.end == Some(End::Cancel) {
        return pick.take()?.restore;
    }
    if on.end == Some(End::Ok) {
        *pick = None;
        return None;
    }
    on.shown = false;
    None
}

/// Whether the editor's own keys wait: egui has them (typing in a field, the
/// picker's hex and number boxes too). The picker being open doesn't hold
/// them: it isn't modal.
pub fn holds_keys(ctx: &egui::Context) -> bool {
    ctx.wants_keyboard_input()
}

/// Called by Details after drawing `entity`, which changed from `before` to
/// `after`: if its colour picker set that colour, the change is the picker's,
/// for Cancel to take back.
pub fn follow(ctx: &egui::Context, entity: Entity, before: &LevelObjectData, after: &LevelObjectData, in_proportion: bool) {
    with(ctx, |pick| {
        let Some(on) = pick.as_mut().filter(|p| p.wrote && p.owner == Some(Owner::Object(entity))) else { return };
        on.wrote = false;
        if let Some(restore) = &mut on.restore {
            restore.took(before, after, in_proportion);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_as_unreal_writes_it_in_srgb_and_linear() {
        let orange = [1.0, 0.5, 0.0, 1.0];
        assert_eq!(hex(orange, false), "FF8000FF");
        assert_eq!(hex(orange, true), "FF3700FF", "0.5 sRGB is 0.214 linear");
        assert_eq!(hex([0.0, 0.0, 0.0, 0.25], false), "00000040");
        for linear in [false, true] {
            let back = parse_hex(&hex(orange, linear), linear).unwrap();
            assert!(back.iter().zip(orange).all(|(a, b)| (a - b).abs() < 0.01), "{back:?}");
        }
        assert_eq!(parse_hex("#ff8000", false), Some([1.0, 128.0 / 255.0, 0.0, 1.0]), "a # and six digits");
        assert_eq!(parse_hex(" 00000080 ", false).map(|c| c[3]), Some(128.0 / 255.0));
        for wrong in ["", "FFF", "FF80", "GG8000", "FF8000F", "ÿÿÿ"] {
            assert_eq!(parse_hex(wrong, false), None, "{wrong}");
        }
    }

    #[test]
    fn hsv_and_back() {
        for colour in [[1.0, 0.0, 0.0], [0.2, 0.6, 0.4], [0.5, 0.5, 0.5], [0.0, 0.0, 0.0], [0.9, 0.1, 0.8]] {
            let back = rgb_of(hsv_of(colour));
            assert!(back.iter().zip(colour).all(|(a, b)| (a - b).abs() < 1e-5), "{colour:?} -> {back:?}");
        }
        assert_eq!(hsv_of([0.0, 1.0, 0.0]), [120.0, 1.0, 1.0]);
        assert_eq!(hsv_of([0.0, 0.0, 0.5])[0], 240.0);
    }

    #[test]
    fn a_grey_keeps_its_hue_and_a_black_its_saturation() {
        let mut pick = ColourPick::new(egui::Id::new("x"), &[1.0, 0.0, 0.0], false, egui::Pos2::ZERO);
        pick.set_hsv([200.0, 0.8, 1.0]);
        pick.set_hsv([200.0, 0.0, 1.0]);
        assert_eq!(pick.hsv[0], 200.0, "white still has the hue dragged to");
        pick.set_hsv([200.0, 0.8, 0.0]);
        pick.set_rgb([0.0, 0.0, 0.0]);
        assert_eq!((pick.hsv[0], pick.hsv[1]), (200.0, 0.8), "black too");
        pick.set_hsv([200.0, 0.8, 1.0]);
        assert!(pick.new[2] > pick.new[0], "back to blue-ish");
    }

    #[test]
    fn a_colour_takes_its_alpha_only_where_the_value_has_one() {
        let mut opaque = ColourPick::new(egui::Id::new("x"), &[0.2, 0.2, 0.2, 0.5], false, egui::Pos2::ZERO);
        assert_eq!(opaque.new[3], 1.0, "a value without alpha is opaque");
        opaque.set_colour([1.0, 0.0, 0.0, 0.25]);
        assert_eq!(opaque.new, [1.0, 0.0, 0.0, 1.0]);
        let mut see_through = ColourPick::new(egui::Id::new("x"), &[0.2, 0.2, 0.2, 0.5], true, egui::Pos2::ZERO);
        assert_eq!(see_through.old[3], 0.5);
        see_through.set_colour([1.0, 0.0, 0.0, 0.25]);
        assert_eq!(see_through.new, [1.0, 0.0, 0.0, 0.25]);
    }

    #[test]
    fn saved_colours_are_added_and_taken_out() {
        let mut saved = SavedColours::default();
        saved.add([1.0, 0.0, 0.0, 1.0], None);
        saved.add([0.0, 1.0, 0.0, 1.0], None);
        saved.add([0.0, 0.0, 1.0, 1.0], Some(0));
        assert_eq!(saved.colours[0], [0.0, 0.0, 1.0, 1.0]);
        saved.remove(1);
        saved.remove(9);
        assert_eq!(saved.colours, [[0.0, 0.0, 1.0, 1.0], [0.0, 1.0, 0.0, 1.0]]);
        for _ in 0..MAX_SAVED {
            saved.add([0.5; 4], None);
        }
        assert_eq!(saved.colours.len(), MAX_SAVED, "the most kept");
    }

    /// One frame of a panel with a swatch for `value`; `events` given to egui.
    fn frame(ctx: &egui::Context, value: &mut [f32; 3], events: Vec<egui::Event>) -> egui::Rect {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let mut rect = egui::Rect::NOTHING;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                rect = swatch(ui, "light_colour", value, false).rect;
                let mut other = [0.0, 0.0, 1.0];
                swatch(ui, "fog_colour", &mut other, false);
                assert_eq!(other, [0.0, 0.0, 1.0], "another row isn't the picker's");
            });
        });
        rect
    }

    fn click(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }
    }

    #[test]
    fn a_click_on_a_swatch_opens_its_picker_which_shows_live_in_the_row() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut value = [1.0, 0.5, 0.0];
        let rect = frame(&ctx, &mut value, vec![]);
        assert!(!is_open(&ctx));
        frame(&ctx, &mut value, vec![egui::Event::PointerMoved(rect.center())]);
        frame(&ctx, &mut value, vec![click(rect.center(), true)]);
        frame(&ctx, &mut value, vec![click(rect.center(), false)]);
        let pick = current(&ctx).expect("opened");
        assert_eq!(pick.row, egui::Id::new(("colour swatch", "light_colour")));
        assert_eq!((pick.old, pick.new), ([1.0, 0.5, 0.0, 1.0], [1.0, 0.5, 0.0, 1.0]));

        // What's chosen goes into the row as it's drawn.
        with(&ctx, |pick| pick.as_mut().unwrap().set_rgb([0.0, 1.0, 0.0]));
        frame(&ctx, &mut value, vec![]);
        assert_eq!(value, [0.0, 1.0, 0.0]);
        assert!(current(&ctx).unwrap().shown);

        // Asked by name (screenshots) opens it too.
        store(&ctx, None);
        open_of(&ctx, "light_colour");
        frame(&ctx, &mut value, vec![]);
        assert!(is_open(&ctx));
    }

    #[test]
    fn it_ends_on_ok_cancel_and_by_itself_as_cancel() {
        let lamp = Entity::from_raw(7);
        let object_owned = || {
            let mut pick = ColourPick::new(egui::Id::new("x"), &[1.0; 3], false, egui::Pos2::ZERO);
            pick.owner = Some(Owner::Object(lamp));
            pick.restore = Some(Restore::Objects(vec![]));
            Some(pick)
        };

        // Still going: shown is looked at again next frame.
        const EDITING: [bool; 2] = [false, false];
        let mut pick = object_owned();
        assert!(end_if_done(&mut pick, Some(lamp), EDITING, 0).is_none());
        assert!(pick.as_ref().is_some_and(|p| !p.shown && p.playing == Some(false)));
        // Its row not drawn since: cancelled, with what to put back.
        assert!(matches!(end_if_done(&mut pick, Some(lamp), EDITING, 0), Some(Restore::Objects(_))));
        assert!(pick.is_none());

        let ended = |mut pick: Option<ColourPick>, main, editing: bool, end| {
            if let Some(on) = pick.as_mut() {
                on.end = end;
                on.playing = Some(false);
            }
            let restore = end_if_done(&mut pick, main, [!editing; 2], 0);
            assert!(pick.is_none(), "ended");
            restore.is_some()
        };
        assert!(!ended(object_owned(), Some(lamp), true, Some(End::Ok)), "OK keeps the colour");
        assert!(ended(object_owned(), Some(lamp), true, Some(End::Cancel)), "Cancel puts it back");
        assert!(ended(object_owned(), Some(Entity::from_raw(8)), true, None), "another object shown");
        assert!(ended(object_owned(), None, true, None), "nothing selected");
        assert!(ended(object_owned(), Some(lamp), false, None), "Play");
        assert!(ended(object_owned(), Some(lamp), false, Some(End::Ok)), "Play, even after OK in the same frame");
        let mut unclaimed = object_owned();
        unclaimed.as_mut().unwrap().owner = None;
        ended(unclaimed, None, true, None);
    }

    #[test]
    fn opened_while_playing_it_stays_until_play_stops() {
        let lamp = Entity::from_raw(7);
        let mut pick = Some(ColourPick::new(egui::Id::new("x"), &[1.0; 3], false, egui::Pos2::ZERO));
        pick.as_mut().unwrap().owner = Some(Owner::Object(lamp));
        // The frame it opens, while playing, and the next ones.
        for _ in 0..3 {
            pick.as_mut().unwrap().shown = true;
            assert!(end_if_done(&mut pick, Some(lamp), [true, true], 0).is_none());
            assert_eq!(pick.as_ref().map(|p| p.playing), Some(Some(true)), "still open");
        }
        // Stop about to happen: cancelled.
        pick.as_mut().unwrap().shown = true;
        end_if_done(&mut pick, Some(lamp), [true, false], 0);
        assert!(pick.is_none());

        // Stopped already: nothing put back, as the level is as it was.
        let mut pick = Some(ColourPick::new(egui::Id::new("x"), &[1.0; 3], false, egui::Pos2::ZERO));
        let on = pick.as_mut().unwrap();
        (on.owner, on.restore, on.playing) = (Some(Owner::Object(lamp)), Some(Restore::Objects(vec![])), Some(true));
        assert!(end_if_done(&mut pick, Some(lamp), [false, false], 0).is_none() && pick.is_none());

        // Opened while editing the frame Play is asked for: never kept.
        let mut pick = Some(ColourPick::new(egui::Id::new("x"), &[1.0; 3], false, egui::Pos2::ZERO));
        pick.as_mut().unwrap().owner = Some(Owner::Object(lamp));
        end_if_done(&mut pick, None, [false, true], 0);
        assert!(pick.is_none());
    }

    #[test]
    fn esc_cancels_and_the_eyedropper_takes_only_a_click_in_the_viewport() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut saved = SavedColours::default();
        let viewport = egui::Rect::from_min_size(egui::pos2(500.0, 300.0), egui::vec2(200.0, 100.0));
        let mut run = |pick: &mut ColourPick, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut sample = None;
            let _ = ctx.run(input, |ctx| sample = window(ctx, pick, &mut saved, Some(viewport)));
            sample
        };
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: default() };
        let mut pick = ColourPick::new(egui::Id::new("x"), &[1.0; 3], false, egui::pos2(10.0, 10.0));
        run(&mut pick, vec![]);
        assert!(pick.window.width() > 300.0, "drawn: {:?}", pick.window);

        // The eyedropper: Esc stops it only.
        pick.dropper = Dropper::Armed;
        run(&mut pick, vec![key(egui::Key::Escape)]);
        assert_eq!((pick.dropper, pick.end), (Dropper::Off, None));
        // A click outside the viewport turns it off.
        pick.dropper = Dropper::Armed;
        let outside = egui::pos2(780.0, 20.0);
        run(&mut pick, vec![egui::Event::PointerMoved(outside), click(outside, true)]);
        run(&mut pick, vec![click(outside, false)]);
        assert_eq!(pick.dropper, Dropper::Off);
        // A click in the viewport's picture asks for that pixel.
        pick.dropper = Dropper::Armed;
        let inside = egui::pos2(550.0, 375.0);
        run(&mut pick, vec![egui::Event::PointerMoved(inside), click(inside, true)]);
        let sample = run(&mut pick, vec![click(inside, false)]);
        assert_eq!(sample, Some(egui::vec2(0.25, 0.75)));
        assert_eq!(pick.dropper, Dropper::Sampling);

        // Typed into Hex: Enter takes it, Esc keeps the colour.
        pick.dropper = Dropper::Off;
        let hex_id = egui::Id::new(("colour picker hex", 1));
        let mut typed = |pick: &mut ColourPick, text: &str, end: egui::Key| {
            ctx.memory_mut(|m| m.request_focus(hex_id));
            run(pick, vec![]);
            assert!(ctx.memory(|m| m.has_focus(hex_id)), "typing in it");
            pick.hex[1] = text.into();
            run(pick, vec![key(end)]);
            run(pick, vec![]);
        };
        let before = pick.new;
        typed(&mut pick, "00FF00FF", egui::Key::Escape);
        assert_eq!((pick.new, pick.end), (before, None), "Esc in the box: kept, and not Cancel");
        assert_eq!(pick.hex[1], hex(before, false), "the box shows the colour again");
        typed(&mut pick, "00FF00FF", egui::Key::Enter);
        assert_eq!(pick.new, [0.0, 1.0, 0.0, 1.0], "Enter takes it");

        // Esc with the focus elsewhere (the last click was in the viewport)
        // and the mouse off the window is the editor's.
        assert!(!pick.focused && !pick.escape);
        run(&mut pick, vec![key(egui::Key::Escape)]);
        assert_eq!(pick.end, None);
        // With the mouse over it, it's Cancel.
        let over = pick.window.center();
        run(&mut pick, vec![egui::Event::PointerMoved(over)]);
        assert!(pick.escape);
        run(&mut pick, vec![key(egui::Key::Escape)]);
        assert_eq!(pick.end, Some(End::Cancel));
    }

    #[test]
    fn it_is_not_modal_the_editor_keeps_its_keys_and_clicks() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut saved = SavedColours::default();
        let viewport = egui::Rect::from_min_size(egui::pos2(500.0, 300.0), egui::vec2(200.0, 100.0));
        let editor_clicked = std::cell::Cell::new(false);
        let mut run = |pick: &mut ColourPick, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                window(ctx, pick, &mut saved, Some(viewport));
                // The editor under it, as the docked panels (drawn after it).
                egui::CentralPanel::default().show(ctx, |ui| {
                    if ui.allocate_rect(ui.max_rect(), egui::Sense::click()).clicked() {
                        editor_clicked.set(true);
                    }
                });
            });
        };
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: default() };
        let mut pick = ColourPick::new(egui::Id::new("x"), &[1.0; 3], false, egui::pos2(10.0, 10.0));
        run(&mut pick, vec![]);
        store(&ctx, Some(pick.clone()));
        assert!(pick.focused && pick.escape, "it has the focus when it opens");
        assert!(!holds_keys(&ctx), "W / E / R, F, Delete, Ctrl+S... go on working");
        assert!(!crate::menu::menus_open(&ctx), "not a popup the shortcuts wait for");

        // A click in the viewport is the viewport's (its layer is under it),
        // and takes the focus; the picker stays.
        let inside = egui::pos2(600.0, 350.0);
        run(&mut pick, vec![egui::Event::PointerMoved(inside)]);
        run(&mut pick, vec![click(inside, true)]);
        run(&mut pick, vec![click(inside, false)]);
        assert!(editor_clicked.take(), "the editor took the click");
        assert_eq!((pick.end, pick.focused, pick.escape), (None, false, false));
        assert_eq!(pick.dropper, Dropper::Off, "no eyedropper: nothing sampled");
        // A click on it takes the focus back; the window is over the editor.
        let on_it = pick.window.left_top() + egui::vec2(40.0, 60.0);
        run(&mut pick, vec![egui::Event::PointerMoved(on_it)]);
        run(&mut pick, vec![click(on_it, true)]);
        run(&mut pick, vec![click(on_it, false), egui::Event::PointerMoved(inside)]);
        assert!(!editor_clicked.take(), "the window is over the editor");
        assert!(pick.focused && pick.escape && pick.end.is_none());

        // Typing in its boxes holds the keys, and Esc there is the box's.
        let hex_id = egui::Id::new(("colour picker hex", 1));
        ctx.memory_mut(|m| m.request_focus(hex_id));
        run(&mut pick, vec![]);
        assert!(holds_keys(&ctx) && !pick.escape);
        ctx.memory_mut(|m| m.surrender_focus(hex_id));
        run(&mut pick, vec![]);

        // The eyedropper on: the whole screen is its, under the window.
        pick.dropper = Dropper::Armed;
        run(&mut pick, vec![]);
        let elsewhere = egui::pos2(780.0, 580.0);
        let dropper = egui::Id::new("colour picker window").with("eyedropper");
        assert_eq!(ctx.layer_id_at(elsewhere).map(|l| l.id), Some(dropper), "clicks don't reach the editor");
        assert_eq!(ctx.layer_id_at(on_it).map(|l| l.id), Some(egui::Id::new("colour picker window")), "the window on top");
        store(&ctx, Some(pick.clone()));
        assert!(dropper_on(&ctx));
        run(&mut pick, vec![egui::Event::PointerMoved(elsewhere)]);
        run(&mut pick, vec![click(elsewhere, true)]);
        run(&mut pick, vec![click(elsewhere, false)]);
        assert!(!editor_clicked.take(), "the eyedropper's click, not the editor's");
        assert_eq!(pick.dropper, Dropper::Off, "outside the viewport's picture: off");
        pick.dropper = Dropper::Armed;
        run(&mut pick, vec![]);
        run(&mut pick, vec![key(egui::Key::Escape)]);
        assert_eq!((pick.dropper, pick.end), (Dropper::Off, None), "Esc stops it only");
        run(&mut pick, vec![]);
        assert_eq!(ctx.layer_id_at(elsewhere), Some(egui::LayerId::background()), "the editor's again");
    }

    #[test]
    fn another_swatch_clicked_keeps_this_colour_and_opens_its_own() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut value = [1.0, 0.5, 0.0];
        let rect = frame(&ctx, &mut value, vec![]);
        open_of(&ctx, "light_colour");
        frame(&ctx, &mut value, vec![]);
        with(&ctx, |pick| pick.as_mut().unwrap().set_rgb([0.0, 1.0, 0.0]));
        frame(&ctx, &mut value, vec![]);
        assert!(current(&ctx).unwrap().wrote, "the row set the colour");
        // Fog colour's swatch sits under the light's.
        let fog = rect.center() + egui::vec2(0.0, rect.height() + 4.0);
        frame(&ctx, &mut value, vec![egui::Event::PointerMoved(fog), click(fog, true)]);
        frame(&ctx, &mut value, vec![click(fog, false)]);
        let pick = current(&ctx).unwrap();
        assert_eq!((pick.row, pick.end), (egui::Id::new(("colour swatch", "light_colour")), Some(End::Ok)));
        // Ended after the panels, as OK: nothing put back, the history free.
        let (status, ended) = end_now(&ctx, None, false, None, [false; 2], 0);
        assert!(!status.open && ended.is_none() && !is_open(&ctx));
        assert_eq!(value, [0.0, 1.0, 0.0], "kept");
        // Next frame Fog colour's opens.
        let _ = ctx.run(default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                swatch(ui, "light_colour", &mut value, false);
                let mut fog = [0.0, 0.0, 1.0];
                swatch(ui, "fog_colour", &mut fog, false);
            });
        });
        assert_eq!(current(&ctx).map(|p| p.row), Some(egui::Id::new(("colour swatch", "fog_colour"))));
    }
}
