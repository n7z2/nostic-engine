//! Asset pickers in Details, as Unreal 5.8's (`SObjectPropertyEntryBox`): a
//! thumbnail of the chosen asset, a dropdown with its name that opens Unreal's
//! asset menu (**Current Asset**: Copy, Paste, Clear; **Browse**: a search box and
//! the assets of the right kind, each with its thumbnail), and two buttons under
//! it: **Use Selected Asset from Content Browser** (an arrow) and **Browse to
//! Asset in Content Browser** (a magnifying glass). A sound's thumbnail plays it
//! when clicked, as Unreal's play button on a sound's thumbnail. A data file has a
//! third button, which opens it (`data_assets`).
//!
//! An asset dragged from Assets onto a picker is chosen; one that can't be says why
//! by the mouse.
//!
//! The picker fits the width of its row: a long name is cut short with `…`.

use std::cell::RefCell;

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{level::BUILTIN_CHECKER, sound::is_sound_file};

use crate::{
    content::{self, ContentKind, DraggedAsset},
    property_menu,
    sound_ui::listen_to_file,
    theme::{self, icons},
    thumbs::{self, Picture, Thumbnails},
    ui::EditorState,
};

/// Width and height of the thumbnail in a row of Details (Unreal's are 64; 48
/// here, so the dropdown and the buttons beside it fill its height).
pub const THUMBNAIL: f32 = 48.0;
/// Room kept at the end of a row for its reset arrow.
const RESET_ROOM: f32 = 22.0;
/// The narrowest a picker's name gets, in a narrow panel.
const MIN_NAME: f32 = 56.0;
/// The narrowest a picker's name gets beside its thumbnail: narrower, the
/// thumbnail is left out.
const NAME_WITH_THUMBNAIL: f32 = 100.0;
/// Width of the dropdown's list of assets.
const LIST_WIDTH: f32 = 280.0;
/// Height of the list in the dropdown, and of the whole dropdown about.
const LIST_HEIGHT: f32 = 280.0;
const MENU_HEIGHT: f32 = LIST_HEIGHT + 170.0;

/// What pickers need from outside the object being edited: what's selected in
/// the Content Browser, and the thumbnails it shows.
#[derive(Default)]
pub struct Library<'w> {
    /// The file or folder last chosen in the Content Browser.
    pub in_browser: Option<String>,
    pictures: Option<RefCell<(&'w mut Thumbnails, &'w Assets<Image>)>>,
}

impl<'w> Library<'w> {
    /// `pictures`: the thumbnails and the images they're made of, if there are any.
    pub fn new(in_browser: Option<String>, pictures: Option<(&'w mut Thumbnails, &'w Assets<Image>)>) -> Self {
        Self { in_browser, pictures: pictures.map(RefCell::new) }
    }

    /// The thumbnail of `path` (asked for if it isn't made yet), or its kind's
    /// icon where there are no thumbnails (tests).
    fn picture(&self, path: &str, kind: ContentKind) -> Picture {
        if path == BUILTIN_CHECKER {
            return Picture::Icon(icons::CHECKERBOARD, kind.color());
        }
        if kind == ContentKind::Sound && !is_sound_file(path) {
            return Picture::Icon(icons::FOLDER, theme::kind::FOLDER);
        }
        match &self.pictures {
            Some(cell) => {
                let mut pictures = cell.borrow_mut();
                let (thumbs, images) = &mut *pictures;
                thumbs.picture(path, kind, images)
            }
            None => Picture::Icon(kind.icon(), kind.color()),
        }
    }
}

/// What a picker chooses from.
#[derive(Clone, Copy)]
pub struct Choice<'a> {
    pub kind: ContentKind,
    /// What nothing chosen means ("None", "Its own", "Test pattern"): shown then,
    /// and what Clear goes back to.
    pub none: &'a str,
    /// The assets it can be: paths in `assets/` (a sound may be a folder).
    pub files: &'a [String],
    /// It always has an asset (a model's file): no Clear, nothing pasted as none.
    pub required: bool,
    /// For a data asset: the kind of data it must be ("" where the game doesn't say,
    /// and for other assets); for a data table, the kind of its rows ("" for any).
    pub data_kind: &'a str,
}

impl Choice<'_> {
    /// Why `dragged` can't be chosen here; none if it can.
    fn refuses(&self, dragged: &DraggedAsset) -> Option<String> {
        let DraggedAsset { path, what } = dragged;
        let wanted = match (self.kind, self.data_kind) {
            _ if self.has(path) => return None,
            (ContentKind::Data, "") => return Some("The game doesn't say which kind of data goes here".into()),
            (ContentKind::Data, kind) => kind,
            // A table of another kind of rows.
            (ContentKind::DataTable, kind) if !kind.is_empty() => return Some(format!("Not a table of {kind} rows")),
            (kind, _) => kind.label(),
        };
        Some(if what == wanted {
            "Not one of those it can be".to_owned()
        } else {
            format!("{}, not {}", sentence(&with_article(what)), with_article(wanted))
        })
    }

    fn has(&self, path: &str) -> bool {
        self.files.iter().any(|f| f == path)
    }

    /// The name shown for `path`: its file name, a folder with its icon.
    fn name(&self, path: &str) -> String {
        if path == BUILTIN_CHECKER {
            return "Checker".to_owned();
        }
        let name = content::file_name(path);
        if self.kind == ContentKind::Sound && !is_sound_file(path) {
            format!("{}  {name}", icons::FOLDER)
        } else {
            name.to_owned()
        }
    }
}

/// "an Item", "a Key".
fn with_article(what: &str) -> String {
    let an = what.starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u']);
    format!("{} {what}", if an { "an" } else { "a" })
}

/// `text` with a capital first.
fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// Whether `path` is found by what's typed in a picker's search box: every word
/// in it, in any case, anywhere in the path (as Unreal's asset search).
pub fn found_by(path: &str, search: &str) -> bool {
    let path = path.to_lowercase();
    search.split_whitespace().all(|word| path.contains(&word.to_lowercase()))
}

/// Opens the dropdown of the picker called `id` the next time it's drawn, as a
/// click on it would (screenshots, `--properties-picker`).
pub fn open_picker_of(ctx: &egui::Context, id: &str) {
    ctx.data_mut(|d| d.insert_temp(open_request(), id.to_owned()));
}

fn open_request() -> egui::Id {
    egui::Id::new("open asset picker")
}

/// A picker for `chosen`, as Unreal's: the thumbnail, the dropdown and its two
/// buttons. `id` tells pickers of one panel apart. Gives true if it changed.
pub fn asset_picker(
    ui: &mut egui::Ui,
    id: &str,
    chosen: &mut Option<String>,
    choice: Choice,
    library: &Library,
    commands: &mut Commands,
) -> bool {
    picker(ui, id, chosen, choice, library, commands, RowValue::Optional)
}

/// How the picker's row keeps its value, so a paste is stored that way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RowValue {
    /// `Some("…")` or `None` (textures, videos, models).
    Optional,
    /// `"…"`, `""` for none (sounds).
    Text,
}

fn picker(
    ui: &mut egui::Ui,
    id: &str,
    chosen: &mut Option<String>,
    choice: Choice,
    library: &Library,
    commands: &mut Commands,
    row: RowValue,
) -> bool {
    let before = chosen.clone();
    only_paste_assets(ui.ctx(), chosen, choice, row);
    // The width its grid column had (at least room for a name), but no further
    // than the panel's edge (in an array's element: its dropdown's place,
    // `array_field`), where it leaves its thumbnail out before the name gets
    // short, then gives way down to a short name.
    let wanted = (ui.available_width() - RESET_ROOM).max(THUMBNAIL + 4.0 + 140.0);
    let visible = ui.clip_rect().right() - ui.cursor().min.x - RESET_ROOM;
    let with_thumbnail = visible >= THUMBNAIL + 4.0 + NAME_WITH_THUMBNAIL;
    let beside = if with_thumbnail { THUMBNAIL + 4.0 } else { 0.0 };
    let room = wanted.min(visible).max(beside + MIN_NAME);
    let place = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if with_thumbnail {
            thumbnail(ui, id, chosen.as_deref(), choice, library, commands);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let width = (room - beside).min(320.0);
            dropdown(ui, id, chosen, choice, library, width);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let usable = library.in_browser.as_deref().filter(|p| choice.has(p));
                let kind = choice.kind.label().to_lowercase();
                let use_selected = small_button(ui, icons::ARROW_CIRCLE_LEFT, usable.is_some())
                    .on_hover_text("Use the asset selected in Assets")
                    .on_disabled_hover_text(format!("Use the asset selected in Assets: select a {kind} there first"));
                if use_selected.clicked() {
                    *chosen = usable.map(str::to_owned);
                }
                let shown = chosen.clone().filter(|p| choice.has(p));
                let browse = small_button(ui, icons::MAGNIFYING_GLASS, shown.is_some())
                    .on_hover_text("Show in Assets")
                    .on_disabled_hover_text(format!("Show in Assets: no {kind} chosen"));
                if let (true, Some(path)) = (browse.clicked(), shown.clone()) {
                    commands.queue(move |world: &mut World| world.resource_mut::<EditorState>().content.reveal(&path));
                }
                if let ContentKind::Data | ContentKind::Model = choice.kind {
                    let what = if choice.kind == ContentKind::Data { "Open it, to change its settings" } else { "Open it, to see all it has" };
                    let open = small_button(ui, icons::ARROW_SQUARE_OUT, shown.is_some())
                        .on_hover_text(what)
                        .on_disabled_hover_text(format!("Open it: no {kind} chosen"));
                    if let (true, Some(path)) = (open.clicked(), shown) {
                        commands.queue(move |world: &mut World| crate::content::open_asset(world, &path));
                    }
                }
            });
        });
    });
    if ui.is_enabled() {
        take_dropped(ui, &place.response, chosen, &choice);
    }
    *chosen != before
}

/// An asset dragged from Assets over the picker drawn at `place`: let go there, it's
/// chosen; one it can't be says why.
fn take_dropped(ui: &egui::Ui, place: &egui::Response, chosen: &mut Option<String>, choice: &Choice) {
    let Some(dragged) = place.dnd_hover_payload::<DraggedAsset>() else { return };
    if let Some(why) = choice.refuses(&dragged) {
        theme::drag_refused(ui, place.rect, &why);
        return;
    }
    theme::drop_mark(ui, place.rect);
    if place.dnd_release_payload::<DraggedAsset>().is_some() {
        *chosen = Some(dragged.path.clone());
    }
}

/// While its row pastes (its own Paste, the right-click menu's or a section's
/// Paste All), only an asset of its kind is taken, or nothing where it may be
/// none, as Unreal checks a pasted asset's class; anything else is the usual
/// "Can't paste" toast. The text is the row's value as it's pasted: `Some("…")`,
/// `"…"` or a plain path; what's stored is the asset read from it, written as
/// the row keeps its value ([`stored_text`]).
fn only_paste_assets(ctx: &egui::Context, chosen: &Option<String>, choice: Choice, row: RowValue) {
    if !property_menu::is_pasting(ctx) {
        return;
    }
    let files = choice.files.to_vec();
    let current = chosen.clone();
    let (required, kind) = (choice.required, choice.kind);
    property_menu::only_paste_for_this_row(ctx, move |text| {
        let path = pasted_path(text);
        let fits = match &path {
            None => !required,
            Some(path) => {
                files.contains(path)
                    || current.as_ref() == Some(path)
                    || (kind == ContentKind::Image && path == BUILTIN_CHECKER)
            }
        };
        fits.then(|| stored_text(path, row))
    });
}

/// An asset (`None` for none) as its row's value is written: `Some("…")` /
/// `None`, or `"…"` / `""`.
fn stored_text(path: Option<String>, row: RowValue) -> String {
    match row {
        RowValue::Optional => property_menu::value_text(&path),
        RowValue::Text => property_menu::value_text(&path.unwrap_or_default()),
    }
}

/// The asset in a pasted value's text, whichever kind of row it was copied
/// from: `Some("…")` or `None` (a texture's row), `"…"` (a sound's row, `""`
/// for none) or a plain path. `None` for none.
fn pasted_path(text: &str) -> Option<String> {
    let text = text.trim();
    let path = ron::from_str::<Option<String>>(text)
        .or_else(|_| ron::from_str::<String>(text).map(Some))
        .unwrap_or_else(|_| Some(text.to_owned()));
    path.filter(|p| !p.is_empty())
}

/// [`asset_picker`] for a value where nothing chosen is "" (sounds).
pub fn asset_picker_text(
    ui: &mut egui::Ui,
    id: &str,
    chosen: &mut String,
    choice: Choice,
    library: &Library,
    commands: &mut Commands,
) -> bool {
    let mut path = (!chosen.is_empty()).then(|| chosen.clone());
    let changed = picker(ui, id, &mut path, choice, library, commands, RowValue::Text);
    if changed {
        *chosen = path.unwrap_or_default();
    }
    changed
}

fn small_button(ui: &mut egui::Ui, icon: &str, enabled: bool) -> egui::Response {
    let button = egui::Button::new(egui::RichText::new(icon).size(14.0)).frame(false).min_size(egui::vec2(20.0, 20.0));
    ui.add_enabled(enabled, button)
}

/// The chosen asset's thumbnail, with the colour of its kind along the bottom as
/// Unreal's; hovering shows what it is, and a sound's plays when clicked.
fn thumbnail(ui: &mut egui::Ui, id: &str, chosen: Option<&str>, choice: Choice, library: &Library, commands: &mut Commands) {
    // A little room above and below, apart from the rows around it.
    let (cell, _) = ui.allocate_exact_size(egui::vec2(THUMBNAIL, THUMBNAIL + 6.0), egui::Sense::hover());
    let rect = egui::Rect::from_center_size(cell.center(), egui::vec2(THUMBNAIL, THUMBNAIL));
    // By the picker's own id: pickers drawn in one grid (a class's sound
    // fields) share their `Ui`'s id.
    let response = ui.interact(rect, ui.make_persistent_id(("asset thumbnail", id)), egui::Sense::click());
    let missing = chosen.is_some_and(|p| p != BUILTIN_CHECKER && !choice.has(p));
    let can_play = choice.kind == ContentKind::Sound && chosen.is_some() && !missing;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 3.0, theme::BG_THUMB);
        let inner = rect.shrink(2.0);
        let picture = match chosen {
            None => Picture::Icon(choice.kind.icon(), theme::TEXT_DIM.gamma_multiply(0.5)),
            Some(_) if missing => Picture::Icon(icons::WARNING, theme::STOP),
            Some(path) => library.picture(path, choice.kind),
        };
        thumbs::paint(painter, inner, &picture, THUMBNAIL * 0.42);
        if can_play && response.hovered() {
            painter.circle_filled(rect.center(), 12.0, egui::Color32::from_black_alpha(170));
            let font = egui::FontId::proportional(14.0);
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, icons::PLAY, font, egui::Color32::WHITE);
        }
    }
    if can_play && response.clicked() {
        if let Some(path) = chosen {
            listen_to_file(commands, path);
        }
    }
    let kind = choice.kind.label();
    response.on_hover_ui(|ui| match chosen {
        None => drop(ui.label(format!("{}: no {} chosen", choice.none, kind.to_lowercase()))),
        Some(path) => {
            ui.label(egui::RichText::new(choice.name(path)).strong());
            if missing {
                ui.colored_label(theme::STOP, format!("Missing: {path} isn't in assets/"));
            } else if path == BUILTIN_CHECKER {
                ui.weak(format!("{kind} · the engine's own"));
            } else {
                ui.weak(format!("{kind} · {path}"));
            }
            if can_play {
                ui.weak("Click to listen");
            }
        }
    });
}

/// The dropdown: the chosen asset's name, cut short to `width`; open, Unreal's
/// asset menu.
fn dropdown(ui: &mut egui::Ui, id: &str, chosen: &mut Option<String>, choice: Choice, library: &Library, width: f32) {
    let popup = ui.make_persistent_id(("asset picker", id));
    open_if_asked(ui, id, popup);
    let missing = chosen.as_deref().is_some_and(|p| p != BUILTIN_CHECKER && !choice.has(p));
    let (text, colour) = match chosen.as_deref() {
        None => (choice.none.to_owned(), theme::TEXT),
        Some(path) if missing => (choice.name(path), MISSING),
        Some(path) => (choice.name(path), theme::TEXT),
    };
    let hint = match chosen.as_deref() {
        None => format!("{}. Choose a {} from assets/", choice.none, choice.kind.label().to_lowercase()),
        Some(path) => path.to_owned(),
    };
    let button = dropdown_button(ui, popup, &text, colour, width).on_hover_text(hint);
    dropdown_menu(ui, popup, &button, |ui| menu(ui, popup, chosen, choice, library));
}

/// The colour of a name that isn't there any more (a missing file or object).
pub(crate) const MISSING: egui::Color32 = theme::WARNING;

/// Opens `popup` if [`open_picker_of`] asked for the picker called `id`.
pub(crate) fn open_if_asked(ui: &egui::Ui, id: &str, popup: egui::Id) {
    if ui.data(|d| d.get_temp::<String>(open_request())).as_deref() == Some(id) {
        ui.data_mut(|d| d.remove::<String>(open_request()));
        ui.memory_mut(|m| m.open_popup(popup));
    }
}

/// A picker's dropdown button, `width` wide: `text` cut short with … to fit,
/// and a caret; lit while `popup` is open, and a click opens or closes it.
pub(crate) fn dropdown_button(ui: &mut egui::Ui, popup: egui::Id, text: &str, colour: egui::Color32, width: f32) -> egui::Response {
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    let (rect, button) = ui.allocate_exact_size(size, egui::Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, ui.is_enabled(), text));
    let open = ui.memory(|m| m.is_popup_open(popup));
    if ui.is_rect_visible(rect) {
        let look = if open { &ui.visuals().widgets.open } else { ui.style().interact(&button) };
        let painter = ui.painter();
        painter.rect(rect, look.corner_radius, look.weak_bg_fill, look.bg_stroke, egui::StrokeKind::Inside);
        let pad = ui.spacing().button_padding.x;
        let font = egui::TextStyle::Button.resolve(ui.style());
        // Cut short with … to fit, never wider than the row.
        let galley = theme::fitted(ui, text, font.clone(), colour, rect.width() - pad * 2.0 - 16.0, 1);
        painter.galley(egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0), galley, colour);
        let caret = egui::pos2(rect.right() - pad, rect.center().y);
        painter.text(caret, egui::Align2::RIGHT_CENTER, icons::CARET_DOWN, font, look.text_color());
    }
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    button
}

/// The menu of a picker's dropdown `button`, while `popup` is open: a real
/// egui popup, below it or above where there's no room below (as Unreal's
/// menus), closed by a click outside.
pub(crate) fn dropdown_menu(ui: &egui::Ui, popup: egui::Id, button: &egui::Response, add: impl FnOnce(&mut egui::Ui)) {
    let close = egui::PopupCloseBehavior::CloseOnClickOutside;
    let room_below = ui.ctx().screen_rect().bottom() - button.rect.bottom();
    let place = if room_below < MENU_HEIGHT { egui::AboveOrBelow::Above } else { egui::AboveOrBelow::Below };
    egui::popup::popup_above_or_below_widget(ui, popup, button, place, close, add);
    if !ui.memory(|m| m.is_popup_open(popup)) {
        ui.data_mut(|d| d.remove::<bool>(popup.with("shown")));
    }
}

/// The search box of a picker's menu, focused when the menu opens (then
/// empty); gives what's typed and whether the menu has just opened.
pub(crate) fn search_box(ui: &mut egui::Ui, popup: egui::Id, hint: &str) -> (String, bool) {
    let search_id = popup.with("search");
    let mut search: String = ui.data(|d| d.get_temp(search_id)).unwrap_or_default();
    let fresh = !ui.data(|d| d.get_temp::<bool>(popup.with("shown")).unwrap_or(false));
    if fresh {
        search.clear();
    }
    let hint = format!("{}  {hint}", icons::MAGNIFYING_GLASS);
    let field = ui.add(egui::TextEdit::singleline(&mut search).hint_text(hint).desired_width(f32::INFINITY));
    if fresh {
        field.request_focus();
    }
    ui.data_mut(|d| {
        d.insert_temp(search_id, search.clone());
        d.insert_temp(popup.with("shown"), true);
    });
    (search, fresh)
}

/// "N items" under a picker's list.
pub(crate) fn item_count(ui: &mut egui::Ui, count: usize) {
    ui.weak(if count == 1 { "1 item".to_owned() } else { format!("{count} items") });
}

/// Unreal's asset menu (its CURRENT ASSET and BROWSE are our CHOSEN and IN
/// ASSETS): the chosen asset's Copy, Paste and Clear, then a
/// search box and the assets to choose from.
fn menu(ui: &mut egui::Ui, popup: egui::Id, chosen: &mut Option<String>, choice: Choice, library: &Library) {
    ui.set_min_width(LIST_WIDTH);
    let ctx = ui.ctx().clone();
    let close = || ctx.memory_mut(|m| m.close_popup());
    theme::menu_heading(ui, "CHOSEN");
    if theme::menu_row(ui, icons::COPY, "Copy", "", chosen.is_some()).on_hover_text("Copy this asset's path").clicked() {
        property_menu::choose_for_this_row(ui.ctx(), property_menu::Action::Copy);
        close();
    }
    if theme::menu_row(ui, icons::CLIPBOARD_TEXT, "Paste", "", true).on_hover_text("Paste an asset's path from the clipboard").clicked() {
        property_menu::choose_for_this_row(ui.ctx(), property_menu::Action::Paste);
        close();
    }
    let why_not = if choice.required { "It always has one" } else { "Nothing is chosen" };
    let clear = theme::menu_line(ui, icons::X, "Clear", "", chosen.is_some() && !choice.required, why_not);
    if clear.on_hover_text(format!("Back to: {}", choice.none)).clicked() {
        *chosen = None;
        close();
    }
    ui.add_space(2.0);
    theme::menu_heading(ui, "IN ASSETS");
    let (search, fresh) = search_box(ui, popup, &format!("Search {}", plural(choice.kind)));
    let found: Vec<&String> = choice.files.iter().filter(|p| found_by(p, &search)).collect();
    egui::ScrollArea::vertical().max_height(LIST_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
        for path in &found {
            let current = chosen.as_deref() == Some(path.as_str());
            let row = list_row(ui, path, current, choice, library);
            // Opened, the list shows the current asset, as Unreal's.
            if fresh && current {
                row.scroll_to_me(Some(egui::Align::Center));
            }
            if row.clicked() {
                *chosen = Some((*path).clone());
                close();
            }
        }
        if found.is_empty() {
            ui.weak(if choice.files.is_empty() { "None in assets/ yet" } else { "No asset with that name" });
        }
    });
    item_count(ui, found.len());
}

/// A line of the list: a small thumbnail, the name and the folder it's in.
fn list_row(ui: &mut egui::Ui, path: &str, selected: bool, choice: Choice, library: &Library) -> egui::Response {
    let size = egui::vec2(ui.available_width(), 28.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let name = choice.name(path);
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &name));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 3.0, theme::SELECTED);
        } else if response.hovered() {
            painter.rect_filled(rect, 3.0, theme::BG_HOVER);
        }
        let thumb = egui::Rect::from_min_size(rect.left_top() + egui::vec2(3.0, 2.0), egui::vec2(24.0, 24.0));
        painter.rect_filled(thumb, 2.0, theme::BG_THUMB);
        thumbs::paint(painter, thumb, &library.picture(path, choice.kind), 14.0);
        let font = egui::TextStyle::Button.resolve(ui.style());
        let left = thumb.right() + 6.0;
        let width = rect.right() - left - 4.0;
        let name = theme::fitted(ui, &name, font, theme::TEXT, width * 0.6, 1);
        let name_width = name.size().x;
        painter.galley(egui::pos2(left, rect.center().y - name.size().y / 2.0), name, theme::TEXT);
        let folder = content::parent(path);
        if !folder.is_empty() {
            let small = egui::FontId::proportional(11.0);
            let folder = theme::fitted(ui, folder, small, theme::TEXT_DIM, width - name_width - 10.0, 1);
            let at = egui::pos2(rect.right() - 4.0 - folder.size().x, rect.center().y - folder.size().y / 2.0);
            painter.galley(at, folder, theme::TEXT_DIM);
        }
    }
    let hover = if choice.kind == ContentKind::Sound && !is_sound_file(path) {
        format!("{path}\nA random sound from this folder each time")
    } else {
        path.to_owned()
    };
    response.on_hover_text(hover)
}

fn plural(kind: ContentKind) -> String {
    let one = kind.label().to_lowercase();
    // ("animation states" is already)
    if one.ends_with('s') { one } else { format!("{one}s") }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::world::CommandQueue;

    use super::*;

    #[test]
    fn its_search_names_the_kind_once_more_than_one() {
        assert_eq!((plural(ContentKind::Model), plural(ContentKind::AnimationStates)), ("models".to_owned(), "animation states".to_owned()));
    }

    #[test]
    fn a_pasted_asset_is_read_whichever_row_it_came_from() {
        assert_eq!(pasted_path(r#"Some("Textures/wood.png")"#).as_deref(), Some("Textures/wood.png"));
        assert_eq!(pasted_path("None"), None);
        assert_eq!(pasted_path(r#""Sounds/door.ogg""#).as_deref(), Some("Sounds/door.ogg"));
        assert_eq!(pasted_path(r#""""#), None);
        assert_eq!(pasted_path(" Sounds/door.ogg ").as_deref(), Some("Sounds/door.ogg"));
        assert_eq!(pasted_path(""), None);
    }

    #[test]
    fn search_finds_every_word_anywhere_in_the_path() {
        assert!(found_by("Textures/Walls/brick_red.png", ""));
        assert!(found_by("Textures/Walls/brick_red.png", "BRICK"));
        assert!(found_by("Textures/Walls/brick_red.png", "walls red"));
        assert!(!found_by("Textures/Walls/brick_red.png", "walls blue"));
    }

    const FILES: [&str; 3] = ["Textures/wood.png", "Textures/Walls/a_very_long_name_of_a_brick_wall_texture_from_somewhere.png", "Textures/tile.png"];

    /// Draws one frame of a picker for `chosen` in a panel `width` wide, the
    /// Content Browser's selection being `in_browser`; gives what was drawn
    /// (each text and its rectangle) and the world after the commands.
    fn frame(
        ctx: &egui::Context,
        chosen: &mut Option<String>,
        in_browser: Option<&str>,
        width: f32,
        events: Vec<egui::Event>,
    ) -> (Vec<(String, egui::Rect)>, World) {
        let files: Vec<String> = FILES.map(str::to_owned).to_vec();
        let choice = Choice { kind: ContentKind::Image, none: "None", files: &files, required: false, data_kind: "" };
        let library = Library { in_browser: in_browser.map(str::to_owned), pictures: None };
        let mut world = World::new();
        world.init_resource::<EditorState>();
        let mut queue = CommandQueue::default();
        let mut commands = Commands::new(&mut queue, &world);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 400.0));
        let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                asset_picker(ui, "texture", chosen, choice, &library, &mut commands);
            });
        });
        queue.apply(&mut world);
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
                _ => None,
            })
            .collect();
        (texts, world)
    }

    fn click(ctx: &egui::Context, chosen: &mut Option<String>, in_browser: Option<&str>, at: egui::Pos2) -> World {
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
        frame(ctx, chosen, in_browser, 400.0, vec![egui::Event::PointerMoved(at)]);
        frame(ctx, chosen, in_browser, 400.0, vec![button(true)]);
        frame(ctx, chosen, in_browser, 400.0, vec![button(false)]).1
    }

    fn find(texts: &[(String, egui::Rect)], text: &str) -> egui::Rect {
        texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).1
    }

    #[test]
    fn pickers_in_one_grid_each_answer_for_themselves() {
        // As a class's two sound fields, drawn into the one grid's `Ui`.
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files: Vec<String> = FILES.map(str::to_owned).to_vec();
        let choice = Choice { kind: ContentKind::Image, none: "None", files: &files, required: false, data_kind: "" };
        let library = Library { in_browser: Some(FILES[2].to_owned()), pictures: None };
        let mut chosen = [None, None];
        let mut arrows = Vec::new();
        let frame = |events: Vec<egui::Event>, chosen: &mut [Option<String>; 2]| {
            let world = World::new();
            let mut queue = CommandQueue::default();
            let mut commands = Commands::new(&mut queue, &world);
            let input = egui::RawInput { events, ..Default::default() };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::Grid::new("fields").show(ui, |ui| {
                        for (name, value) in ["first", "second"].into_iter().zip(chosen.iter_mut()) {
                            ui.label(name);
                            asset_picker(ui, name, value, choice, &library, &mut commands);
                            ui.end_row();
                        }
                    });
                });
            });
            // egui paints a warning over widgets that share an id.
            let clash = output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains(" use of ")));
            assert!(!clash, "two widgets of one id");
            output.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == icons::ARROW_CIRCLE_LEFT => Some(t.pos + t.galley.size() / 2.0),
                _ => None,
            }).collect::<Vec<_>>()
        };
        frame(vec![], &mut chosen);
        arrows.extend(frame(vec![], &mut chosen));
        assert_eq!(arrows.len(), 2);
        let at = arrows[0];
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
        frame(vec![egui::Event::PointerMoved(at)], &mut chosen);
        frame(vec![button(true)], &mut chosen);
        frame(vec![button(false)], &mut chosen);
        assert_eq!(chosen, [Some(FILES[2].to_owned()), None], "the first only");
    }

    #[test]
    fn a_long_name_is_cut_short_to_fit_the_row() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut chosen = Some(FILES[1].to_owned());
        frame(&ctx, &mut chosen, None, 300.0, vec![]);
        let (texts, _) = frame(&ctx, &mut chosen, None, 300.0, vec![]);
        let right = texts.iter().map(|(_, r)| r.right()).fold(0.0, f32::max);
        assert!(right <= 300.0 - RESET_ROOM, "drawn out to {right}: {texts:?}");
        let name = find(&texts, FILES[1].rsplit('/').next().unwrap());
        let full = egui::FontId::proportional(13.0);
        let whole = ctx.fonts(|f| f.layout_no_wrap(FILES[1].into(), full, egui::Color32::WHITE)).size().x;
        assert!(name.width() < whole / 2.0, "cut short: {name:?}");
    }

    #[test]
    fn use_selected_takes_the_content_browsers_asset_of_its_kind() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut chosen = None;
        let (texts, _) = frame(&ctx, &mut chosen, Some("Textures/tile.png"), 400.0, vec![]);
        let arrow = find(&texts, icons::ARROW_CIRCLE_LEFT).center();
        click(&ctx, &mut chosen, Some("Textures/tile.png"), arrow);
        assert_eq!(chosen.as_deref(), Some("Textures/tile.png"));
        // A sound selected there isn't a texture: nothing changes.
        click(&ctx, &mut chosen, Some("Sounds/door.ogg"), arrow);
        assert_eq!(chosen.as_deref(), Some("Textures/tile.png"));
    }

    #[test]
    fn browse_to_shows_the_asset_in_the_content_browser() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut chosen = Some("Textures/wood.png".to_owned());
        let (texts, _) = frame(&ctx, &mut chosen, None, 400.0, vec![]);
        let glass = find(&texts, icons::MAGNIFYING_GLASS).center();
        let mut world = click(&ctx, &mut chosen, None, glass);
        let content = &mut world.resource_mut::<EditorState>().content;
        assert_eq!(content.selected(), Some("Textures/wood.png"));
        assert!(content.take_show_request(), "the Content Browser is shown");
    }

    #[test]
    fn the_dropdown_lists_searches_chooses_and_clears() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut chosen = None;
        open_picker_of(&ctx, "texture");
        frame(&ctx, &mut chosen, None, 400.0, vec![]);
        let (texts, _) = frame(&ctx, &mut chosen, None, 400.0, vec![]);
        find(&texts, "CHOSEN");
        find(&texts, "3 items");
        // The search box has the keys: typing narrows the list.
        frame(&ctx, &mut chosen, None, 400.0, vec![egui::Event::Text("til".into())]);
        let (texts, _) = frame(&ctx, &mut chosen, None, 400.0, vec![]);
        find(&texts, "1 item");
        let tile = find(&texts, "tile.png").center();
        click(&ctx, &mut chosen, None, tile);
        assert_eq!(chosen.as_deref(), Some("Textures/tile.png"));
        let (texts, _) = frame(&ctx, &mut chosen, None, 400.0, vec![]);
        assert!(!texts.iter().any(|(t, _)| t == "CHOSEN"), "closed once chosen");
        // Opened again, the search is empty and Clear goes back to None.
        open_picker_of(&ctx, "texture");
        let texts = (0..2).map(|_| frame(&ctx, &mut chosen, None, 400.0, vec![]).0).last().unwrap();
        find(&texts, "3 items");
        let clear = find(&texts, "Clear").center();
        click(&ctx, &mut chosen, None, clear);
        assert_eq!(chosen, None);
    }
    /// A data asset dragged from Assets over a picker of the kind Item, and let go of.
    #[test]
    fn an_asset_dropped_on_it_is_chosen_if_its_of_the_right_kind() {
        let files = ["Items/Tape.data.ron".to_owned()];
        let choice = |data_kind| Choice { kind: ContentKind::Data, none: "None", files: &files, required: false, data_kind };
        let dropped = |path: &str, what: &str, enabled: bool| {
            let ctx = egui::Context::default();
            ctx.set_fonts(theme::fonts());
            let mut chosen = None;
            let mut told = Vec::new();
            let at = egui::pos2(60.0, 20.0);
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
            for events in [vec![], vec![egui::Event::PointerMoved(at), button(true)], vec![], vec![button(false)]] {
                let world = World::new();
                let mut queue = CommandQueue::default();
                let mut commands = Commands::new(&mut queue, &world);
                let input = egui::RawInput { events, ..default() };
                let output = ctx.run(input, |ctx| {
                    if ctx.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                        egui::DragAndDrop::set_payload(ctx, DraggedAsset { path: path.into(), what: what.into() });
                    }
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add_enabled_ui(enabled, |ui| asset_picker(ui, "item", &mut chosen, choice("Item"), &Library::default(), &mut commands));
                    });
                });
                told.extend(output.shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                }));
            }
            (chosen, told)
        };
        assert_eq!(dropped("Items/Tape.data.ron", "Item", true).0.as_deref(), Some("Items/Tape.data.ron"));
        assert_eq!(dropped("Items/Tape.data.ron", "Item", false).0, None, "nothing can be changed now");
        let (chosen, told) = dropped("Items/Key.data.ron", "Key", true);
        assert!(chosen.is_none() && told.iter().any(|t| t.contains("A Key, not an Item")), "{told:?}");

        let refuses = |data_kind, path: &str, what: &str| choice(data_kind).refuses(&DraggedAsset { path: path.into(), what: what.into() });
        assert_eq!(refuses("Item", "Meshes", "Folder").as_deref(), Some("A Folder, not an Item"));
        assert_eq!(refuses("Item", "Items/Old.data.ron", "Item").as_deref(), Some("Not one of those it can be"));
        assert!(refuses("", "Items/Old.data.ron", "Item").unwrap().contains("doesn't say"));
        let picture = Choice { kind: ContentKind::Image, data_kind: "", ..choice("") };
        let model = DraggedAsset { path: "Meshes/sofa.glb".into(), what: ContentKind::Model.label().into() };
        assert_eq!(picture.refuses(&model), Some(format!("A {}, not {}", ContentKind::Model.label(), with_article(ContentKind::Image.label()))));
    }
}
