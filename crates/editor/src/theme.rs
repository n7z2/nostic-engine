//! Editor look & feel: the editor's own dark charcoal theme with a muted amber
//! accent (rule 15), rounded panels with dark gaps between them, and the icons
//! of the open Phosphor font. Every colour the editor's chrome uses is here.

use bevy::prelude::*;
use bevy_egui::{
    egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle},
    EguiContexts,
};
pub use egui_phosphor::regular as icons;

/// The accent: muted amber. Lines, outlines and lit icons.
pub const ACCENT: Color32 = Color32::from_rgb(214, 154, 72);
/// Pale amber: text on a selected row and the outline of a box being typed in.
pub const ACCENT_LIGHT: Color32 = Color32::from_rgb(242, 208, 156);
/// Darker amber, filling a button with white text on it (Save, Recover).
pub const ACCENT_FILL: Color32 = Color32::from_rgb(150, 100, 40);
/// What's selected: a row, a tile, a lit toggle.
pub const SELECTED: Color32 = Color32::from_rgb(92, 66, 34);
/// A pinned row's pin and a key on the Timeline.
pub const PINNED: Color32 = ACCENT;

pub const PLAY: Color32 = Color32::from_rgb(52, 158, 90);
pub const STOP: Color32 = Color32::from_rgb(222, 88, 76);
/// Something missing or wrong that isn't an error yet (a missing file or class).
pub const WARNING: Color32 = Color32::from_rgb(232, 128, 92);
/// Something that fits (the object picker's tick, the FPS counter).
pub const GOOD: Color32 = Color32::from_rgb(132, 206, 112);
/// The Timeline's time line.
pub const PLAYHEAD: Color32 = Color32::from_rgb(240, 92, 56);

pub const TEXT: Color32 = Color32::from_rgb(216, 212, 204);
pub const TEXT_DIM: Color32 = Color32::from_rgb(152, 148, 140);

/// Between panels. The greys are neutral charcoal, a touch warm, never blue.
pub const BG_DARKEST: Color32 = Color32::from_rgb(13, 13, 12);
pub const BG_BAR: Color32 = Color32::from_rgb(20, 20, 19);
pub const BG_PANEL: Color32 = Color32::from_rgb(28, 27, 26);
/// Behind a picture of an asset (a tile, a picker's thumbnail).
pub const BG_THUMB: Color32 = Color32::from_rgb(37, 36, 34);
pub const BG_WIDGET: Color32 = Color32::from_rgb(44, 43, 41);
pub const BG_HOVER: Color32 = Color32::from_rgb(57, 55, 52);
const BG_ACTIVE: Color32 = Color32::from_rgb(70, 67, 62);
const BG_FAINT: Color32 = Color32::from_rgb(34, 33, 31);
const BG_RAIL: Color32 = Color32::from_rgb(66, 64, 60);
const LINE: Color32 = Color32::from_rgb(46, 45, 42);
const BORDER: Color32 = Color32::from_rgb(9, 9, 8);

/// The chosen one of a few buttons side by side ([`segmented`]): a lighter
/// grey, not the amber of a selection.
pub const CHOSEN: Color32 = Color32::from_rgb(88, 85, 80);
/// A section's title strip ([`section`]), darker than the panel.
pub const BG_SECTION: Color32 = Color32::from_rgb(19, 19, 18);

/// The squares behind a see-through colour.
pub const CHECKER: [Color32; 2] = [Color32::from_gray(200), Color32::from_gray(120)];
/// The squares behind a see-through picture (the Texture tab), dark as the panels.
pub const PICTURE_SQUARES: [Color32; 2] = [Color32::from_gray(66), Color32::from_gray(48)];

/// Shapes the editor draws in the viewport over the level (helpers, bounds,
/// the grid), in Bevy's colours.
pub mod shape {
    use bevy::color::Color;
    pub const PARTICLES: Color = Color::srgb(0.93, 0.67, 0.86);
    pub const SOUND_ZONE: Color = Color::srgb(0.3, 0.78, 0.67);
    pub const EFFECT_VOLUME: Color = PARTICLES;
    /// A Bake Bounds' box: a warm yellow, as the lights' baked light.
    pub const BAKE_BOUNDS: Color = Color::srgb(0.95, 0.82, 0.35);
    /// A Navigation Bounds' box: a soft green, as where characters can go.
    pub const NAVIGATION_BOUNDS: Color = Color::srgb(0.45, 0.85, 0.5);
    /// The navigation mesh (Show > Navigation): a brighter green, its polygons' edges.
    pub const NAVIGATION: Color = Color::srgb(0.35, 1.0, 0.45);
    pub const HEIGHT_FOG: Color = Color::srgb(0.72, 0.78, 0.88);
    pub const EMPTY: Color = Color::srgb(0.77, 0.53, 0.94);
    pub const CAMERA: Color = Color::srgb(0.85, 0.85, 0.9);
    pub const SOUND: Color = Color::srgb(0.3, 0.9, 1.0);
    /// Every object's box (Show > Bounds).
    pub const BOUNDS: Color = Color::srgba(0.6, 0.65, 0.75, 0.35);
    /// The box of the selected object last chosen, and of the others selected: amber.
    pub const SELECTED_MAIN: Color = Color::srgb(1.0, 0.8, 0.1);
    pub const SELECTED_OTHER: Color = Color::srgb(0.85, 0.5, 0.1);
    pub const GRID_FAINT: Color = Color::srgba(0.7, 0.72, 0.8, 0.12);
    pub const GRID_STRONG: Color = Color::srgba(0.7, 0.72, 0.8, 0.3);
}

/// One of the theme's colours as Bevy's (for a camera's clear colour).
pub fn bevy_colour(c: Color32) -> Color {
    Color::srgba_u8(c.r(), c.g(), c.b(), c.a())
}

/// The width left in a row out to the panel's visible right edge: a row that
/// gives way to a narrow panel (vector boxes, a colour swatch) measures this.
pub fn width_left(ui: &egui::Ui) -> f32 {
    ui.available_width().min(ui.clip_rect().right() - ui.cursor().min.x)
}

/// How far a section's rows are indented.
pub const INDENT: f32 = 14.0;
/// Room inside a panel, left and right.
pub const PANEL_MARGIN: i8 = 8;

/// The gap between two panels, dark.
pub const PANEL_GAP: f32 = 4.0;
/// How round a panel's corners are.
pub const PANEL_RADIUS: u8 = 6;
/// How round a button's or a box's corners are.
pub const WIDGET_RADIUS: u8 = 4;

/// The Curve tab's colours: a vector's or colour curve's channels (X, Y, Z or R, G, B,
/// and A), and a chosen key's tangent handles.
pub mod curve {
    use super::Color32;
    pub const RED: Color32 = Color32::from_rgb(226, 98, 86);
    pub const GREEN: Color32 = Color32::from_rgb(124, 198, 106);
    pub const BLUE: Color32 = Color32::from_rgb(96, 150, 232);
    pub const ALPHA: Color32 = Color32::from_rgb(200, 198, 192);
    pub const HANDLE: Color32 = Color32::from_gray(235);
}

/// Colour per kind of thing, the same in every panel.
pub mod kind {
    use super::Color32;
    pub const FOLDER: Color32 = Color32::from_rgb(214, 170, 92);
    pub const MODEL: Color32 = Color32::from_rgb(96, 176, 232);
    pub const SHAPE: Color32 = Color32::from_rgb(150, 158, 176);
    pub const PREFAB: Color32 = Color32::from_rgb(120, 142, 255);
    pub const LIGHT: Color32 = Color32::from_rgb(246, 208, 96);
    pub const SOUND: Color32 = Color32::from_rgb(78, 200, 172);
    pub const CHARACTER: Color32 = Color32::from_rgb(232, 128, 112);
    pub const EVENT: Color32 = Color32::from_rgb(196, 134, 240);
    pub const SKY: Color32 = Color32::from_rgb(134, 176, 250);
    pub const EFFECT: Color32 = Color32::from_rgb(236, 170, 220);
    pub const IMAGE: Color32 = Color32::from_rgb(214, 110, 140);
    pub const LEVEL: Color32 = Color32::from_rgb(240, 150, 80);
    /// A shader, green.
    pub const SHADER: Color32 = Color32::from_rgb(110, 190, 90);
    /// A data asset, lime.
    pub const DATA: Color32 = Color32::from_rgb(190, 214, 70);

    /// Every kind's colour, for the tests.
    #[cfg(test)]
    pub const ALL: [Color32; 14] =
        [FOLDER, MODEL, SHAPE, PREFAB, LIGHT, SOUND, CHARACTER, EVENT, SKY, EFFECT, IMAGE, LEVEL, SHADER, DATA];
}

pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [
        ("inter", include_bytes!("../fonts/Inter-Regular.ttf").as_slice()),
        ("inter_semibold", include_bytes!("../fonts/Inter-SemiBold.ttf")),
    ] {
        fonts.font_data.insert(name.into(), egui::FontData::from_static(bytes).into());
    }
    let icons = egui_phosphor::Variant::Regular.font_data();
    fonts.font_data.insert("icons".into(), icons.into());
    let normal = fonts.families.entry(FontFamily::Proportional).or_default();
    // Letters first: the icon font has empty ones.
    normal.splice(0..0, ["inter".into(), "icons".into()]);
    let mut bold = normal.clone();
    bold[0] = "inter_semibold".into();
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    fonts
}

/// Fonts arrive a frame after they're set; panels have to wait for them.
#[derive(Resource, Default)]
pub struct ThemeReady(bool);

pub fn ready(ready: Res<ThemeReady>) -> bool {
    ready.0
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Applies the theme once, as soon as the egui context exists.
pub fn apply_theme(
    mut contexts: EguiContexts,
    mut done: Local<bool>,
    mut ready: ResMut<ThemeReady>,
) {
    if ready.0 {
        return;
    }
    let Some(ctx) = contexts.try_ctx_mut() else {
        return;
    };
    if *done {
        let bold = FontFamily::Name("bold".into());
        ready.0 = ctx.fonts(|fonts| fonts.families().contains(&bold));
        return;
    }

    ctx.set_fonts(fonts());
    ctx.set_visuals(visuals());
    ctx.style_mut(spacing);

    *done = true;
}

/// The editor's colours on egui's widgets: charcoal, lit amber when selected,
/// pressed or typed in.
pub fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG_PANEL;
    v.window_fill = BG_PANEL;
    v.extreme_bg_color = BG_DARKEST;
    v.faint_bg_color = BG_FAINT;
    v.code_bg_color = BG_DARKEST;
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.window_corner_radius = CornerRadius::same(PANEL_RADIUS + 2);
    v.menu_corner_radius = CornerRadius::same(PANEL_RADIUS);
    // Selected rows and lit toggles; a box being typed in gets the pale outline.
    v.selection.bg_fill = SELECTED;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_LIGHT);
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = WARNING;
    v.error_fg_color = STOP;

    // A section's rows are indented without a line beside them.
    v.indent_has_left_vline = false;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.5 };
    v.slider_trailing_fill = true;

    let radius = CornerRadius::same(WIDGET_RADIUS);
    v.widgets.noninteractive.bg_fill = BG_PANEL;
    v.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.noninteractive.corner_radius = radius;

    v.widgets.inactive.bg_fill = BG_RAIL;
    v.widgets.inactive.weak_bg_fill = BG_WIDGET;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.corner_radius = radius;

    v.widgets.hovered.bg_fill = BG_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    v.widgets.hovered.expansion = 0.0;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.corner_radius = radius;

    v.widgets.active.bg_fill = BG_ACTIVE;
    v.widgets.active.weak_bg_fill = BG_ACTIVE;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    v.widgets.active.expansion = 0.0;
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.corner_radius = radius;

    v.widgets.open = v.widgets.active;
    v
}

/// The editor's spacing and type sizes.
pub fn spacing(style: &mut egui::Style) {
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    // A scroll bar always shown at the right of a panel whose contents don't
    // fit (egui's default only shows a thin one under the mouse).
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.interact_size.y = 24.0;
    style.spacing.indent = INDENT;
    style.spacing.window_margin = egui::Margin::same(10);
    style.spacing.menu_margin = egui::Margin::same(6);
    style.text_styles = [
        (TextStyle::Heading, bold(15.0)),
        (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
}

/// A row of buttons at the top of a panel shown as a tab (the tab says its
/// name), on the right, the first one outermost.
pub fn panel_bar(ui: &mut egui::Ui, buttons: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(2.0);
    ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons));
    ui.add_space(2.0);
}

/// How tall a section's title strip is.
pub const SECTION_HEIGHT: f32 = 24.0;

/// A section of a panel that can be folded away (Unreal's category): its title
/// a full-width strip darker than the panel, the title in small grey capitals,
/// the arrow on the right; a click on the strip folds or opens it. Its rows
/// are indented, without a line beside them. Gives the strip (for a
/// right-click menu). Open or folded is kept as egui's own header kept it.
pub fn section<R>(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::Response {
    // The id egui's own header kept it under (while the editor runs).
    let id = ui.make_persistent_id(egui::Id::new(title));
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true);
    ui.add_space(2.0);
    let size = egui::vec2(ui.available_width(), SECTION_HEIGHT);
    let (rect, header) = ui.allocate_exact_size(size, egui::Sense::click());
    header.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::CollapsingHeader, true, title));
    if header.clicked() {
        state.toggle(ui);
    }
    if ui.is_rect_visible(rect) {
        let colour = if header.hovered() { TEXT } else { TEXT_DIM };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(WIDGET_RADIUS), BG_SECTION);
        let mut job = egui::text::LayoutJob::default();
        let format = egui::TextFormat { font_id: bold(11.0), color: colour, extra_letter_spacing: 0.6, ..Default::default() };
        job.append(&title.to_uppercase(), 0.0, format);
        let galley = ui.fonts(|fonts| fonts.layout_job(job));
        let at = egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, colour);
        let arrow = if state.is_open() { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        let arrow_at = egui::pos2(rect.right() - 8.0, rect.center().y);
        painter.text(arrow_at, egui::Align2::RIGHT_CENTER, arrow, FontId::proportional(12.0), colour);
    }
    ui.add_space(2.0);
    state.show_body_indented(&header, ui, add);
    ui.add_space(4.0);
    header
}

/// A button that is only an icon.
pub fn icon_button(ui: &mut egui::Ui, icon: &str, hint: &str) -> egui::Response {
    let button = egui::Button::new(egui::RichText::new(icon).size(16.0)).frame(false);
    ui.add(button).on_hover_text(hint)
}

pub fn search_field(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) {
    let hint = format!("{}  {hint}", icons::MAGNIFYING_GLASS);
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .margin(egui::Margin::symmetric(8, 5))
            .desired_width(width),
    );
}

/// A filled, coloured toolbar button.
pub fn tool_button(ui: &mut egui::Ui, text: &str, fill: Color32, enabled: bool) -> egui::Response {
    let button = egui::Button::new(egui::RichText::new(text).color(Color32::WHITE).font(bold(13.0)))
        .fill(if enabled { fill } else { fill.gamma_multiply(0.3) })
        .min_size(egui::vec2(76.0, 28.0));
    ui.add_enabled(enabled, button)
}

/// A button that can stay pressed.
pub fn toggle(
    ui: &mut egui::Ui,
    on: bool,
    text: impl Into<egui::RichText>,
    hint: &str,
) -> egui::Response {
    let color = if on { Color32::WHITE } else { TEXT_DIM };
    let button = egui::Button::new(text.into().color(color))
        .fill(if on { SELECTED } else { Color32::TRANSPARENT });
    let response = ui.add(button);
    if hint.is_empty() { response } else { response.on_hover_text(hint) }
}

/// Buttons side by side of which one is chosen, plain grey, the chosen one a
/// lighter grey with white text: Unreal's segmented control (Details >
/// Transform > Mobility). Gives true if another was chosen.
pub fn segmented<T: Copy + PartialEq>(ui: &mut egui::Ui, value: &mut T, choices: &[(T, &str, &str)]) -> bool {
    let before = *value;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 1.0;
        let last = choices.len().saturating_sub(1);
        for (i, (choice, text, hint)) in choices.iter().enumerate() {
            let on = *value == *choice;
            let round = |edge: bool| if edge { 4 } else { 0 };
            let corners = egui::CornerRadius { nw: round(i == 0), sw: round(i == 0), ne: round(i == last), se: round(i == last) };
            let label = egui::RichText::new(*text).size(12.5).color(if on { Color32::WHITE } else { TEXT_DIM });
            let button = egui::Button::new(label)
                .fill(if on { CHOSEN } else { BG_WIDGET })
                .corner_radius(corners)
                .min_size(egui::vec2(70.0, 22.0));
            let response = ui.add(button);
            let response = if hint.is_empty() { response } else { response.on_hover_text(*hint) };
            if response.clicked() {
                *value = *choice;
            }
        }
    });
    *value != before
}

/// The arrow of an entry inside a section (a trigger filter, a sound group),
/// for egui's `CollapsingHeader::icon`: on the left, as a tree's, the same
/// caret as the Scene's rows and the sections' strips.
pub fn tree_arrow(ui: &mut egui::Ui, openness: f32, response: &egui::Response) {
    let arrow = if openness > 0.5 { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    let colour = if response.hovered() { TEXT } else { TEXT_DIM };
    ui.painter().text(response.rect.center(), egui::Align2::CENTER_CENTER, arrow, FontId::proportional(12.0), colour);
}

/// Room at a vector box's left for its letter ([`axis_box`]).
pub const AXIS_LETTER_ROOM: f32 = 11.0;
/// Room inside a vector box, left and right of its number.
const AXIS_BOX_PADDING: f32 = 4.0;

/// One box of a vector (Location's X, Y or Z): a plain box, `letter` small and
/// grey inside it on the left, the number (`number`, a number box) at its
/// right. The whole box is the number box, dragged or clicked anywhere, the
/// letter included; its frame is drawn here (egui's own left out) so the
/// letter sits inside it: lit when hovered, dark and outlined while typed in.
/// Where the box is too narrow for both the letter and `widest` (the widest
/// number shown in its row, so a row's letters show or go together), the
/// number keeps the room.
pub fn axis_box(ui: &mut egui::Ui, size: egui::Vec2, letter: &str, widest: &str, number: impl egui::Widget) -> egui::Response {
    let rect = ui.allocate_space(size).1;
    let behind = ui.painter().add(egui::Shape::Noop);
    // The number at the right, the letter's room left of it.
    let layout = egui::Layout::right_to_left(egui::Align::Center).with_main_justify(true).with_main_align(egui::Align::Max);
    let mut boxed = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    {
        let v = boxed.visuals_mut();
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.bg_fill = Color32::TRANSPARENT;
            w.weak_bg_fill = Color32::TRANSPARENT;
            w.bg_stroke = Stroke::NONE;
        }
        v.extreme_bg_color = Color32::TRANSPARENT;
        v.selection.stroke = Stroke::NONE;
        let spacing = boxed.spacing_mut();
        spacing.interact_size = rect.size();
        spacing.button_padding.x = AXIS_BOX_PADDING;
    }
    let font = TextStyle::Button.resolve(ui.style());
    let wide = ui.painter().layout_no_wrap(widest.to_owned(), font, TEXT).size().x;
    let letter_fits = wide + 2.0 * AXIS_BOX_PADDING + AXIS_LETTER_ROOM <= rect.width();
    let response = boxed.add(number);
    let corners = CornerRadius::same(WIDGET_RADIUS);
    let (fill, stroke) = if response.has_focus() {
        (BG_DARKEST, ui.visuals().selection.stroke)
    } else {
        (ui.style().interact(&response).weak_bg_fill, Stroke::NONE)
    };
    let shape = egui::epaint::RectShape::new(rect, corners, fill, stroke, egui::StrokeKind::Inside);
    ui.painter().set(behind, shape);
    if letter_fits {
        let at = egui::pos2(rect.left() + AXIS_LETTER_ROOM / 2.0 + 0.5, rect.center().y);
        ui.painter().text(at, egui::Align2::CENTER_CENTER, letter, FontId::proportional(10.5), TEXT_DIM);
    }
    response
}

/// A line in a tree of folders.
pub struct Row<'a> {
    pub depth: usize,
    /// `None`: nothing inside it.
    pub open: Option<bool>,
    pub icon: &'a str,
    pub color: Color32,
    pub text: &'a str,
    /// Small text at the right end.
    pub note: &'a str,
    pub selected: bool,
    /// Greyed out.
    pub faded: bool,
    /// Room kept free at the right end.
    pub room: f32,
}

pub const ROW_HEIGHT: f32 = 24.0;

impl Row<'_> {
    fn text_start(&self) -> f32 {
        4.0 + self.depth as f32 * 14.0 + 38.0
    }

    /// The whole width can be clicked and dragged. The second value is true if
    /// the arrow was clicked, not the row.
    pub fn show(self, ui: &mut egui::Ui, id: egui::Id) -> (egui::Response, bool) {
        let size = egui::vec2(ui.available_width(), ROW_HEIGHT);
        let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
        let rect = ui.allocate_space(size).1;
        ui.spacing_mut().item_spacing.y = gap;
        let response = ui.interact(rect, id, egui::Sense::click_and_drag());
        let text = self.text;
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text));

        let start = rect.left() + self.text_start();
        let on_arrow = |p: egui::Pos2| p.x < start - 18.0 && p.x > start - 42.0;
        let arrow = self.open.is_some()
            && response.clicked()
            && response.interact_pointer_pos().is_some_and(on_arrow);
        if !ui.is_rect_visible(rect) {
            return (response, arrow);
        }
        let fill = if self.selected {
            SELECTED
        } else if response.hovered() {
            BG_WIDGET
        } else {
            Color32::TRANSPARENT
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, fill);
        let icon = |x: f32, icon: &str, size: f32, color| {
            let at = egui::pos2(x, rect.center().y);
            painter.text(at, egui::Align2::CENTER_CENTER, icon, FontId::proportional(size), color);
        };
        if let Some(open) = self.open {
            icon(start - 30.0, if open { icons::CARET_DOWN } else { icons::CARET_RIGHT }, 12.0, TEXT_DIM);
        }
        let color = if self.faded { self.color.gamma_multiply(0.4) } else { self.color };
        icon(start - 12.0, self.icon, 15.0, color);

        let mut end = rect.right() - 6.0 - self.room;
        if !self.note.is_empty() {
            let at = egui::pos2(end, rect.center().y);
            let font = FontId::proportional(11.0);
            let drawn = painter.text(at, egui::Align2::RIGHT_CENTER, self.note, font, TEXT_DIM);
            end = drawn.left() - 6.0;
        }
        let color = match (self.faded, self.selected) {
            (true, _) => TEXT_DIM.gamma_multiply(0.7),
            (_, true) => Color32::WHITE,
            _ => TEXT,
        };
        let galley = fitted(ui, self.text, FontId::proportional(13.0), color, end - start, 1);
        let at = egui::pos2(start, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, color);
        (response, arrow)
    }
}

/// Width of one [`row_switch`].
pub const SWITCH_WIDTH: f32 = 20.0;

/// A small icon at the right end of a row that can be clicked, the first one
/// furthest to the right. Drawn while the mouse is over the row, or always if
/// `on`. Comes after the row, so that it gets the click.
pub fn row_switch(ui: &egui::Ui, row: egui::Rect, place: usize, icon: &str, on: bool, hint: &str) -> bool {
    let middle = row.right() - 4.0 - SWITCH_WIDTH * (place as f32 + 0.5);
    let rect = egui::Rect::from_center_size(
        egui::pos2(middle, row.center().y),
        egui::vec2(SWITCH_WIDTH, row.height()),
    );
    if !(on || ui.rect_contains_pointer(row)) || !ui.is_rect_visible(row) {
        return false;
    }
    let id = ui.id().with((row.top() as i32, place, hint));
    let response = ui.interact(rect, id, egui::Sense::click()).on_hover_text(hint);
    let color = match (response.hovered(), on) {
        (true, _) => Color32::WHITE,
        (_, true) => TEXT,
        _ => TEXT_DIM.gamma_multiply(0.7),
    };
    let font = FontId::proportional(14.0);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, font, color);
    response.clicked()
}

/// Text in at most `rows` lines, ending in … if it doesn't fit.
pub fn fitted(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
    rows: usize,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width.max(10.0));
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    ui.fonts(|fonts| fonts.layout_job(job))
}

/// Shows that something can be dropped here.
pub fn drop_mark(ui: &egui::Ui, rect: egui::Rect) {
    let stroke = Stroke::new(1.5_f32, ACCENT);
    ui.painter().rect_stroke(rect, 4.0, stroke, egui::StrokeKind::Inside);
}

/// What's being dragged, next to the mouse.
pub fn drag_label(ui: &egui::Ui, icon: &str, text: &str) {
    let Some(at) = ui.ctx().pointer_latest_pos() else { return };
    egui::Area::new("drag_label".into())
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(at + egui::vec2(14.0, 8.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(format!("{icon}  {text}"));
            });
        });
}

/// Why what's dragged can't go on `row`, where the mouse is: below it and the
/// [`drag_label`], so both can be read. Solid at once, not faded in.
pub fn drag_refused(ui: &egui::Ui, row: egui::Rect, why: &str) {
    let Some(at) = ui.ctx().pointer_latest_pos() else { return };
    egui::Area::new("drag_refused".into())
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fade_in(false)
        .fixed_pos(egui::pos2(row.left(), row.bottom().max(at.y + 44.0) + 4.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| ui.colored_label(WARNING, format!("{}  {why}", icons::PROHIBIT)));
        });
}

/// Where a menu line's label starts: the icons are in a column before it.
const ICON_COLUMN: f32 = 28.0;

/// A line of a right-click menu as Unreal's: as wide as the menu and lit across
/// when hovered, the icon in a column on the left, the shortcut grey on the
/// right. Greyed out with "Not yet" when it isn't `enabled`. Closes the menu
/// when clicked.
pub fn menu_row(ui: &mut egui::Ui, icon: &str, label: &str, shortcut: &str, enabled: bool) -> egui::Response {
    menu_line(ui, icon, label, shortcut, enabled, "Not yet")
}

/// [`menu_row`], saying `why_not` on hover when it isn't `enabled`.
pub fn menu_line(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    shortcut: &str,
    enabled: bool,
    why_not: &str,
) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let small = egui::FontId::proportional(font.size - 1.0);
    let measure = |text: &str, font: &egui::FontId| {
        ui.painter().layout_no_wrap(text.to_owned(), font.clone(), TEXT).size().x
    };
    let wanted = ICON_COLUMN + measure(label, &font) + 28.0 + measure(shortcut, &small) + 8.0;
    let width = if ui.is_sizing_pass() { wanted } else { ui.available_width().max(wanted) };
    let height = ui.spacing().interact_size.y.max(24.0);
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let lit = enabled && (response.hovered() || response.has_focus());
        let (text, keys) = match (enabled, lit) {
            (false, _) => (TEXT_DIM.gamma_multiply(0.55), TEXT_DIM.gamma_multiply(0.55)),
            (true, true) => (Color32::WHITE, TEXT),
            (true, false) => (TEXT, TEXT_DIM),
        };
        let painter = ui.painter();
        if lit {
            painter.rect_filled(rect, 3.0, BG_HOVER);
        }
        let middle = rect.center().y;
        let icon_at = egui::pos2(rect.left() + ICON_COLUMN / 2.0, middle);
        painter.text(icon_at, egui::Align2::CENTER_CENTER, icon, font.clone(), text);
        let label_at = egui::pos2(rect.left() + ICON_COLUMN, middle);
        painter.text(label_at, egui::Align2::LEFT_CENTER, label, font, text);
        let keys_at = egui::pos2(rect.right() - 8.0, middle);
        painter.text(keys_at, egui::Align2::RIGHT_CENTER, shortcut, small, keys);
    }
    let response = if enabled || why_not.is_empty() { response } else { response.on_hover_text(why_not) };
    if response.clicked() {
        ui.close_menu();
    }
    response
}

/// A line that opens a submenu, laid out as [`menu_row`] with Unreal's arrow
/// (a chevron) at its right in place of egui's triangle.
pub fn submenu<R>(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let font = egui::TextStyle::Button.resolve(ui.style());
    // egui draws the button from this: invisible, as wide as what's painted below.
    let hidden = egui::TextFormat::simple(font.clone(), Color32::TRANSPARENT);
    let mut room = egui::text::LayoutJob::default();
    room.append(label, ICON_COLUMN - ui.spacing().button_padding.x, hidden.clone());
    room.append(" ", 30.0, hidden);
    let shown = ui
        .scope(|ui| {
            // egui's own arrow, drawn in the text colour, made invisible too.
            ui.visuals_mut().override_text_color = Some(Color32::TRANSPARENT);
            ui.menu_button(room, |ui| {
                ui.visuals_mut().override_text_color = None;
                add(ui)
            })
        })
        .inner;
    let rect = shown.response.rect;
    if ui.is_rect_visible(rect) {
        let color = if shown.response.hovered() || shown.inner.is_some() { Color32::WHITE } else { TEXT };
        let painter = ui.painter();
        let middle = rect.center().y;
        let icon_at = egui::pos2(rect.left() + ICON_COLUMN / 2.0, middle);
        painter.text(icon_at, egui::Align2::CENTER_CENTER, icon, font.clone(), color);
        let label_at = egui::pos2(rect.left() + ICON_COLUMN, middle);
        painter.text(label_at, egui::Align2::LEFT_CENTER, label, font.clone(), color);
        let arrow_at = egui::pos2(rect.right() - 6.0, middle);
        painter.text(arrow_at, egui::Align2::RIGHT_CENTER, icons::CARET_RIGHT, font, color);
    }
    shown
}

/// A section's name in a menu, as Unreal's: small grey capitals.
pub fn menu_heading(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().strong().color(TEXT_DIM));
}

/// The look egui gives its own menus, for a menu shown in an [`egui::Area`].
pub fn menu_style(style: &mut egui::Style) {
    style.spacing.button_padding = egui::vec2(2.0, 0.0);
    style.visuals.widgets.active.bg_stroke = Stroke::NONE;
    style.visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
}

/// A menu that isn't opened by a click on a widget, drawn as egui draws its own,
/// with its corner at `at`.
pub fn menu_at<R>(ctx: &egui::Context, id: egui::Id, at: egui::Pos2, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    egui::Area::new(id).kind(egui::UiKind::Menu).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
        menu_style(ui.style_mut());
        egui::Frame::menu(ui.style())
            .show(ui, |ui| ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), add).inner)
            .inner
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG's contrast ratio of two colours, 1 to 21.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let c = egui::Rgba::from(c);
            0.2126 * c.r() + 0.7152 * c.g() + 0.0722 * c.b() + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    /// The hue in degrees, 0 to 360.
    fn hue(c: Color32) -> f32 {
        let [r, g, b] = [c.r(), c.g(), c.b()].map(f32::from);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let h = if max == r { (g - b) / (max - min) } else if max == g { 2.0 + (b - r) / (max - min) } else { 4.0 + (r - g) / (max - min) };
        (h * 60.0).rem_euclid(360.0)
    }

    fn distance(a: Color32, b: Color32) -> f32 {
        let d = |x: u8, y: u8| (f32::from(x) - f32::from(y)).powi(2);
        (d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b())).sqrt()
    }

    const GREYS: [Color32; 12] =
        [BG_DARKEST, BG_BAR, BG_PANEL, BG_THUMB, BG_WIDGET, BG_HOVER, BG_ACTIVE, BG_FAINT, BG_RAIL, BORDER, CHOSEN, BG_SECTION];

    #[test]
    fn the_greys_are_charcoal_not_blue_grey() {
        for c in GREYS {
            // At most a touch warm: red over green over blue, close together.
            let (r, g, b) = (i16::from(c.r()), i16::from(c.g()), i16::from(c.b()));
            assert!(r - b <= 8 && b <= g && g <= r, "{c:?} is tinted");
        }
    }

    #[test]
    fn the_accent_and_selection_are_amber() {
        for c in [ACCENT, ACCENT_LIGHT, ACCENT_FILL, SELECTED, PINNED] {
            assert!((25.0..=45.0).contains(&hue(c)), "{c:?} isn't amber: {}", hue(c));
        }
        let v = visuals();
        assert_eq!((v.selection.bg_fill, v.selection.stroke.color), (SELECTED, ACCENT_LIGHT));
        assert_eq!((v.widgets.active.bg_stroke.color, v.hyperlink_color), (ACCENT, ACCENT));
        // Selected and hovered rows told apart at a glance.
        assert!(distance(SELECTED, BG_HOVER) > 30.0);
    }

    #[test]
    fn text_is_readable_on_every_panel() {
        for bg in [BG_DARKEST, BG_BAR, BG_PANEL, BG_WIDGET, BG_HOVER] {
            assert!(contrast(TEXT, bg) >= 7.0, "text on {bg:?}");
            assert!(contrast(TEXT_DIM, bg) >= 3.5, "dim text on {bg:?}");
        }
        for bg in [BG_DARKEST, BG_BAR, BG_PANEL, BG_WIDGET] {
            assert!(contrast(TEXT_DIM, bg) >= 4.5, "dim text on {bg:?}");
        }
        // Warnings and errors are written on a panel or a bar, and lit on a button.
        for c in [ACCENT, WARNING, STOP, GOOD] {
            for bg in [BG_BAR, BG_PANEL] {
                assert!(contrast(c, bg) >= 4.5, "{c:?} on {bg:?}");
            }
            assert!(contrast(c, BG_WIDGET) >= 3.5, "{c:?} on a button");
        }
        // A vector box's letter and a choice not chosen, on a box, hovered too.
        assert!(contrast(TEXT_DIM, BG_WIDGET) >= 4.5 && contrast(TEXT_DIM, BG_HOVER) >= 3.5);
        assert!(contrast(Color32::WHITE, SELECTED) >= 7.0);
        assert!(contrast(ACCENT_LIGHT, SELECTED) >= 4.5);
        assert!(contrast(TEXT, SELECTED) >= 4.5);
        assert!(contrast(Color32::WHITE, ACCENT_FILL) >= 4.5);
    }

    #[test]
    fn kinds_stand_out_and_apart() {
        for (i, &a) in kind::ALL.iter().enumerate() {
            // A kind's icon is also drawn on a selected row.
            assert!(contrast(a, SELECTED) >= 2.0, "{a:?} on a selected row");
            assert!(contrast(a, BG_PANEL) >= 3.0, "{a:?} on the panel");
            for &b in &kind::ALL[i + 1..] {
                assert!(distance(a, b) >= 30.0, "{a:?} and {b:?} look alike");
            }
        }
    }

    #[test]
    fn a_chosen_button_and_a_section_strip_are_grey_and_readable() {
        // The chosen one lighter than the others, white on it, and not amber.
        assert!(contrast(Color32::WHITE, CHOSEN) >= 4.5);
        assert!(distance(CHOSEN, BG_WIDGET) > 50.0 && distance(CHOSEN, SELECTED) > 30.0);
        // The strip darker than the panel, its grey title readable.
        assert!(BG_SECTION.r() < BG_PANEL.r() && contrast(TEXT_DIM, BG_SECTION) >= 4.5);
    }

    /// The shapes `add` paints in a panel 400 wide, the second frame (fonts
    /// arrive after the first), with `events` in it.
    fn painted(ctx: &egui::Context, events: Vec<egui::Event>, add: &mut dyn FnMut(&mut egui::Ui)) -> Vec<egui::Shape> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 400.0));
        let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| add(ui));
        });
        output.shapes.into_iter().map(|clipped| clipped.shape).collect()
    }

    fn themed() -> egui::Context {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts());
        ctx.set_visuals(visuals());
        ctx.style_mut(spacing);
        ctx
    }

    fn texts(shapes: &[egui::Shape]) -> Vec<(String, egui::Rect, Color32)> {
        shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Text(t) => {
                    let colour = t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color);
                    Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()), colour))
                }
                _ => None,
            })
            .collect()
    }

    fn rects(shapes: &[egui::Shape]) -> Vec<(egui::Rect, Color32)> {
        shapes.iter().filter_map(|shape| match shape {
            egui::Shape::Rect(r) => Some((r.rect, r.fill)),
            _ => None,
        }).collect()
    }

    #[test]
    fn a_section_title_is_a_dark_strip_in_grey_capitals_with_the_arrow_on_the_right() {
        let ctx = themed();
        let mut draw = |ui: &mut egui::Ui| {
            section(ui, "Transform", |ui| ui.label("Location"));
        };
        painted(&ctx, vec![], &mut draw);
        let shapes = painted(&ctx, vec![], &mut draw);
        let texts = texts(&shapes);
        let strip = rects(&shapes).into_iter().find(|(_, fill)| *fill == BG_SECTION).expect("a strip").0;
        let width = ctx.available_rect().width() - 2.0 * ctx.style().spacing.window_margin.left as f32;
        assert!(strip.width() >= width - 1.0, "full width: {strip:?}");
        let find = |text: &str| texts.iter().find(|(t, ..)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).clone();
        let (_, title, colour) = find("TRANSFORM");
        assert!(strip.contains_rect(title) && colour == TEXT_DIM, "{title:?} {colour:?}");
        let (_, arrow, _) = find(icons::CARET_DOWN);
        assert!(arrow.left() > strip.center().x, "the arrow on the right");
        let (_, row, _) = find("Location");
        assert!(row.left() >= strip.left() + INDENT && row.top() >= strip.bottom(), "indented under it");
        // No line beside the rows.
        assert!(!shapes.iter().any(|s| matches!(s, egui::Shape::LineSegment { .. })), "a line drawn");

        // A click on the strip folds it.
        let at = strip.center();
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        painted(&ctx, vec![egui::Event::PointerMoved(at)], &mut draw);
        painted(&ctx, vec![button(true)], &mut draw);
        painted(&ctx, vec![button(false)], &mut draw);
        for _ in 0..30 {
            painted(&ctx, vec![], &mut draw);
        }
        let shapes = painted(&ctx, vec![], &mut draw);
        let folded = self::texts(&shapes);
        assert!(folded.iter().any(|(t, ..)| t == icons::CARET_RIGHT), "folded: {folded:?}");
        assert!(!folded.iter().any(|(t, ..)| t == "Location"), "its rows gone: {folded:?}");
    }

    #[test]
    fn the_chosen_button_is_lighter_grey_not_amber() {
        let ctx = themed();
        let mut chosen = 1;
        let mut draw = |ui: &mut egui::Ui| {
            segmented(ui, &mut chosen, &[(0, "Static", ""), (1, "Movable", "")]);
        };
        painted(&ctx, vec![], &mut draw);
        let shapes = painted(&ctx, vec![], &mut draw);
        let fills: Vec<Color32> = rects(&shapes).into_iter().map(|(_, fill)| fill).collect();
        assert!(fills.contains(&CHOSEN) && fills.contains(&BG_WIDGET), "{fills:?}");
        assert!(!fills.contains(&SELECTED) && !fills.contains(&ACCENT_FILL), "amber: {fills:?}");
        let texts = texts(&shapes);
        let colour = |text: &str| texts.iter().find(|(t, ..)| t == text).unwrap().2;
        assert_eq!((colour("Movable"), colour("Static")), (Color32::WHITE, TEXT_DIM));
    }

    #[test]
    fn a_vector_box_is_plain_with_its_grey_letter_inside_on_the_left() {
        let ctx = themed();
        let mut value = 1.5_f32;
        let mut draw = |ui: &mut egui::Ui| {
            ui.horizontal(|ui| axis_box(ui, egui::vec2(70.0, 24.0), "Y", "1.5", egui::DragValue::new(&mut value)));
        };
        painted(&ctx, vec![], &mut draw);
        let shapes = painted(&ctx, vec![], &mut draw);
        let boxes: Vec<egui::Rect> = rects(&shapes).into_iter().filter(|(_, fill)| *fill == BG_WIDGET).map(|(r, _)| r).collect();
        assert_eq!(boxes.len(), 1, "one box, no frame of egui's in it: {boxes:?}");
        // Nothing coloured on its edge.
        assert!(rects(&shapes).iter().all(|(_, fill)| *fill == BG_WIDGET || *fill == Color32::TRANSPARENT || *fill == BG_PANEL));
        let texts = texts(&shapes);
        let find = |text: &str| texts.iter().find(|(t, ..)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).clone();
        let ((_, letter, colour), (_, number, _)) = (find("Y"), find("1.5"));
        assert!(boxes[0].contains_rect(letter) && boxes[0].contains_rect(number), "{letter:?} {number:?} in {:?}", boxes[0]);
        assert!(letter.right() < number.left() && colour == TEXT_DIM, "{letter:?} left of {number:?}");

        // Dragged from its letter, as from anywhere on it.
        let at = letter.center();
        let button = |pressed, pos| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        painted(&ctx, vec![egui::Event::PointerMoved(at)], &mut draw);
        painted(&ctx, vec![button(true, at)], &mut draw);
        for step in 1..=5 {
            painted(&ctx, vec![egui::Event::PointerMoved(at + egui::vec2(8.0 * step as f32, 0.0))], &mut draw);
        }
        let end = at + egui::vec2(40.0, 0.0);
        painted(&ctx, vec![button(false, end)], &mut draw);
        assert!(value > 1.5, "dragged from the letter: {value}");
    }

    #[test]
    fn a_narrow_vector_box_keeps_its_room_for_the_number() {
        let ctx = themed();
        let mut value = -180.0_f32;
        let mut draw = |ui: &mut egui::Ui| {
            let number = egui::DragValue::new(&mut value).suffix("°");
            ui.horizontal(|ui| axis_box(ui, egui::vec2(56.0, 24.0), "X", "-180.0°", number));
        };
        painted(&ctx, vec![], &mut draw);
        let texts = texts(&painted(&ctx, vec![], &mut draw));
        assert!(texts.iter().any(|(t, ..)| t == "-180°") && !texts.iter().any(|(t, ..)| t == "X"), "{texts:?}");
    }
}
