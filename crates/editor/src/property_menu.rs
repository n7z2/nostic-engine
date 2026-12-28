//! The right-click menu of Details, as Unreal 5.8's: on a value's row **Copy**,
//! **Paste**, **Copy Display Name** and **Reset to Default**; on a section's title
//! **Copy All** and **Paste All** (every value in it). Values go to the system
//! clipboard as text, as in Unreal: here as the level file writes them (RON:
//! `1.5`, `(1.0,2.0,0.0)`, `"Door"`), a section as a `Name=value` line per row.
//! Pasted text that isn't RON is taken as words where the value is words.
//! In Details, a row's menu also has **Add to Favorites** / **Remove from
//! Favourites**, and the row a star left of its name that does the same
//! (`details_view`).
//!
//! A row calls [`row`] after drawing itself; a section calls [`begin_section`] and
//! [`end_section`] around its rows. What's chosen in a menu is done in the next
//! frame by the row or section itself, which knows its value and default; for a
//! paste, `details_tab` reads the clipboard first ([`start_frame`]) and toasts what
//! couldn't be pasted ([`end_frame`]). Another panel with such rows (Data Asset) does
//! the same for its own ([`start_frame_of`]).

use bevy_egui::egui;
use serde::{de::DeserializeOwned, Serialize};

use crate::details_view;
use crate::theme::{self, icons};

/// What can be chosen in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    Paste,
    CopyName,
    Reset,
    CopyAll,
    PasteAll,
    /// Add to Favorites, or Remove from Favorites (`details_view`).
    Favourite,
    /// On a game component's section: takes it off the object
    /// ([`end_section_removable`]).
    Remove,
}

/// Kept in egui's memory between frames.
#[derive(Clone, Default)]
struct MenuState {
    /// The row or section whose menu is open, and where.
    open: Option<(egui::Id, egui::Pos2)>,
    /// Open the menu of the first row (false) or section (true) of this name
    /// (screenshots).
    open_named: Option<(String, bool)>,
    /// Chosen this frame, done in the next.
    chosen: Option<(egui::Id, Action)>,
    /// The panel being drawn, and the one `chosen` was chosen in, with when: its own
    /// next frame does it, no other panel's.
    panel: &'static str,
    chosen_in: (&'static str, u64),
    /// To do this frame.
    doing: Option<(egui::Id, Action)>,
    /// The clipboard's text, read this frame for a paste.
    clipboard: Option<String>,
    /// The section being drawn: its rows as `(name, value as text)`.
    rows: Vec<(String, String)>,
    /// The lines of a Paste All not yet taken by a row of the section.
    pasting: Option<Vec<(String, String)>>,
    pasted: usize,
    /// What couldn't be pasted, for a toast.
    failed: Option<String>,
    /// Chosen by a widget of the row being drawn (an asset picker's Copy or
    /// Paste), for [`row`] to take as its own.
    for_this_row: Option<Action>,
    /// What the row being drawn takes from a paste, by the pasted value's text
    /// (an asset picker: assets of its kind only), for [`row`].
    paste_check: Option<PasteCheck>,
    /// Where each row seen was last drawn, by name ([`place_of`]).
    places: std::collections::HashMap<String, egui::Rect>,
    /// Where each row's value was last drawn, by name ([`value_place_of`]).
    values: std::collections::HashMap<String, egui::Rect>,
    /// The list's item whose rows are drawn now ([`set_item`]).
    item: Option<egui::Id>,
    /// The section kept scrolled to the top of its panel ([`scroll_to_section`]).
    scroll_to: Option<String>,
}

/// What a value pasted into a row, as text, is stored as: the value's text as
/// the row keeps it, or `None` where it doesn't fit.
#[derive(Clone)]
struct PasteCheck(std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>);

const STATE: &str = "properties row menu";

fn with<R>(ctx: &egui::Context, f: impl FnOnce(&mut MenuState) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<MenuState>(egui::Id::new(STATE))))
}

/// Before Details is drawn: what was chosen last frame is done now; for a paste,
/// `read_clipboard` gives the system clipboard's text (only called then).
pub fn start_frame(ctx: &egui::Context, read_clipboard: impl FnOnce() -> Option<String>) {
    start_frame_of(ctx, "", read_clipboard);
}

/// [`start_frame`] for another `panel` whose rows have these menus ("" is
/// Properties), which may be drawn in the same frame.
pub fn start_frame_of(ctx: &egui::Context, panel: &'static str, read_clipboard: impl FnOnce() -> Option<String>) {
    let now = ctx.cumulative_pass_nr();
    let doing = with(ctx, |s| {
        s.panel = panel;
        let (of, when) = s.chosen_in;
        s.doing = if of == panel { s.chosen.take() } else { None };
        // Its panel went before it could: not done when it's back one day.
        if of != panel && when + 2 < now {
            s.chosen = None;
        }
        s.rows.clear();
        s.doing
    });
    let text = matches!(doing, Some((_, Action::Paste | Action::PasteAll))).then(read_clipboard).flatten();
    with(ctx, |s| s.clipboard = text);
}

/// What was chosen last frame isn't done: play stopped in between (`keep`).
pub fn forget_chosen(ctx: &egui::Context) {
    with(ctx, |s| s.chosen = None);
}

/// After Details is drawn: what couldn't be pasted, if anything.
pub fn end_frame(ctx: &egui::Context) -> Option<String> {
    let now = ctx.cumulative_pass_nr();
    with(ctx, |s| {
        if s.chosen.is_some() && s.chosen_in.0 == s.panel {
            s.chosen_in.1 = now;
        }
        s.doing = None;
        s.clipboard = None;
        s.panel = "";
        s.pasting = None;
        s.failed.take()
    })
}

/// Opens the menu of the first row called `name` the next time it's drawn, as a
/// right-click would (screenshots, `--properties-menu`).
pub fn open_menu_of(ctx: &egui::Context, name: &str) {
    with(ctx, |s| s.open_named = Some((name.to_owned(), false)));
}

/// Where the last row called `name` was drawn: its name, then its value, out
/// to the panel's edge (hidden runs drag a row by its name, `--drag`).
pub fn place_of(ctx: &egui::Context, name: &str) -> Option<egui::Rect> {
    with(ctx, |s| s.places.get(name).copied())
}

/// Where the value of the last row called `name` was drawn, after its name
/// (hidden runs drag one of its numbers: `--drag "Size/X,60,0@250"`).
pub fn value_place_of(ctx: &egui::Context, name: &str) -> Option<egui::Rect> {
    with(ctx, |s| s.values.get(name).copied())
}

/// Notes where the value of the row called `name` is drawn ([`value_place_of`]).
pub fn value_drawn(ui: &egui::Ui, name: &str, rect: egui::Rect) {
    if ui.is_visible() && !ui.is_sizing_pass() {
        with(ui.ctx(), |s| s.values.insert(name.to_owned(), rect));
    }
}

/// Keeps the panel scrolled so that the section called `title` is at its top, as
/// a hand on the mouse wheel would (screenshots, `--properties-scroll`).
pub fn scroll_to_section(ctx: &egui::Context, title: &str) {
    with(ctx, |s| s.scroll_to = Some(title.to_owned()));
}

/// Opens the menu of the section called `title`, as a right-click on its title
/// would (screenshots, `--properties-section-menu`).
pub fn open_section_menu_of(ctx: &egui::Context, title: &str) {
    with(ctx, |s| s.open_named = Some((title.to_owned(), true)));
}

/// Chooses `action` for the row being drawn, as its right-click menu would:
/// for a widget inside a row (an asset picker's own Copy and Paste), done in the
/// next frame by the row.
pub fn choose_for_this_row(ctx: &egui::Context, action: Action) {
    with(ctx, |s| s.for_this_row = Some(action));
}

/// Something is being pasted this frame (Paste on a row, or Paste All).
pub fn is_pasting(ctx: &egui::Context) -> bool {
    with(ctx, |s| matches!(s.doing, Some((_, Action::Paste | Action::PasteAll))))
}

/// The row being drawn only takes pasted values that `read` (given the value
/// as text) reads: it gives the value's text as the row keeps it (what's
/// stored), or `None` where it doesn't fit (a "Can't paste" toast). For a
/// widget inside a row (an asset or object picker), while [`is_pasting`].
pub fn only_paste_for_this_row(ctx: &egui::Context, read: impl Fn(&str) -> Option<String> + Send + Sync + 'static) {
    with(ctx, |s| s.paste_check = Some(PasteCheck(std::sync::Arc::new(read))));
}

/// Undoes [`only_paste_for_this_row`] for the row being drawn: its picker is
/// for one part of the row's value (the shader of an element of Post Process
/// Materials), not all of it.
pub fn paste_anything_into_this_row(ctx: &egui::Context) {
    with(ctx, |s| s.paste_check = None);
}

/// Says that `text` can't be pasted into `name` (a toast after the frame).
pub fn cannot_paste(ctx: &egui::Context, name: &str, text: &str) {
    let mut short: String = text.trim().chars().take(40).collect();
    if short.len() < text.trim().len() {
        short.push('…');
    }
    cannot(ctx, format!("Can't paste \"{short}\" into {name}"));
}

/// Says why something asked of a row can't be done (a toast after the frame, as for a
/// paste that doesn't fit): a map's key that's already used.
pub fn cannot(ctx: &egui::Context, why: String) {
    with(ctx, |s| s.failed = Some(why));
}

/// A value a row copies and pastes as text: any value the level's files keep (by
/// [`value_text`] and [`value_from_text`]), or one that's read by what it is (a game
/// component's struct, by its type's reflection).
pub trait RowValue: Clone + PartialEq {
    /// It as clipboard text.
    fn clipboard_text(&self) -> String;
    /// `text` read as a value of the same kind as this one, if it's one.
    fn from_clipboard(&self, text: &str) -> Option<Self>;
}

impl<T: Serialize + DeserializeOwned + Clone + PartialEq> RowValue for T {
    fn clipboard_text(&self) -> String {
        value_text(self)
    }

    fn from_clipboard(&self, text: &str) -> Option<Self> {
        value_from_text(text)
    }
}

/// The rows drawn after this are those of the list's item `item` (a struct's fields
/// under its `[0]`), until it's set back to what this gives (none outside an item):
/// told apart from the same rows of its other items, and copied with their item, not
/// in their section's Copy All and Paste All (the list takes part whole).
pub fn set_item(ctx: &egui::Context, item: Option<egui::Id>) -> Option<egui::Id> {
    with(ctx, |s| std::mem::replace(&mut s.item, item))
}

/// A value as clipboard text.
pub fn value_text<T: Serialize>(value: &T) -> String {
    ron::to_string(value).unwrap_or_default()
}

/// A value from clipboard text; text that isn't RON is taken as words where
/// the value is words (`Door` as `"Door"`), or may be words (a file's path as
/// `Some("textures/wall.png")`).
pub fn value_from_text<T: DeserializeOwned>(text: &str) -> Option<T> {
    let text = text.trim();
    let words = || ron::to_string(text).ok();
    ron::from_str(text)
        .ok()
        .or_else(|| ron::from_str(&words()?).ok())
        .or_else(|| ron::from_str(&format!("Some({})", words()?)).ok())
}

/// A section's rows as clipboard text: a `Name=value` line each.
pub fn section_text(rows: &[(String, String)]) -> String {
    rows.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("\n")
}

/// The `Name=value` lines of clipboard text; others are left out.
pub fn section_lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .filter(|(name, _)| !name.is_empty())
        .collect()
}

/// A row of Details, after it's drawn in `rect`: takes its part in its section's
/// Copy All and Paste All, opens its menu on a right-click in `rect`, and does
/// what was chosen there. Gives the value to set, if any (pasted or reset).
/// `editable`: false where the row is greyed out (Paste and Reset too).
pub fn row<T: RowValue>(ui: &egui::Ui, name: &str, rect: egui::Rect, value: &T, default: Option<&T>, editable: bool) -> Option<T> {
    let item = with(ui.ctx(), |s| s.item);
    let id = ui.id().with(("details row", name, item));
    row_with_id(ui, id, name, rect, value, default, editable, true)
}

/// [`row`] with its own `id` (rows of one name in one grid: an array's
/// `[0]`). `in_section`: whether it takes part in its section's Copy
/// All and Paste All (an array's element doesn't: its array does, whole).
#[allow(clippy::too_many_arguments)]
pub fn row_with_id<T: RowValue>(
    ui: &egui::Ui,
    id: egui::Id,
    name: &str,
    rect: egui::Rect,
    value: &T,
    default: Option<&T>,
    editable: bool,
    in_section: bool,
) -> Option<T> {
    let ctx = ui.ctx().clone();
    let text = value.clipboard_text();
    // Drawn unseen to be counted (`details_view::section_shows`): not a row
    // of its section, nor one a right-click opens. A grid's first, measuring
    // pass is unseen too but is the row (a Paste All fills it). A list item's
    // rows go with their item.
    let unseen = !ui.is_visible() && !ui.is_sizing_pass();
    let in_section = in_section && !unseen && with(&ctx, |s| s.item.is_none());
    let now = ctx.cumulative_pass_nr();
    let (doing, clipboard, line, check) = with(&ctx, |s| {
        if let Some(action) = s.for_this_row.take() {
            (s.chosen, s.chosen_in) = (Some((id, action)), (s.panel, now));
        }
        let check = s.paste_check.take();
        if in_section {
            s.rows.push((name.to_owned(), text.clone()));
        }
        if !unseen && !ui.is_sizing_pass() {
            s.places.insert(name.to_owned(), rect);
        }
        let line = s.pasting.as_mut().filter(|_| editable && in_section).and_then(|lines| {
            let at = lines.iter().position(|(n, _)| n == name)?;
            Some(lines.remove(at).1)
        });
        let doing = s.doing.filter(|(on, _)| *on == id).map(|(_, action)| action);
        (doing, s.clipboard.clone(), line, check)
    });
    // What `text` pastes as: the value, `Err(true)` where it's a value but
    // doesn't fit (the row's check), `Err(false)` where it isn't one.
    let paste = |text: &str| -> Result<T, bool> {
        let read = value.from_clipboard(text).ok_or(false)?;
        match &check {
            None => Ok(read),
            // Stored as the check read it, not as typed (`"x.png"` into a texture).
            Some(check) => (check.0)(text).and_then(|kept| value.from_clipboard(&kept)).ok_or(true),
        }
    };
    let mut new = None;
    if let Some(line) = line {
        match paste(&line) {
            Ok(pasted) => {
                with(&ctx, |s| s.pasted += 1);
                new = Some(pasted);
            }
            // Counted as taken, so the section doesn't also say nothing fitted.
            Err(true) => {
                with(&ctx, |s| s.pasted += 1);
                cannot_paste(&ctx, name, &line);
            }
            Err(false) => {}
        }
    }
    match doing {
        Some(Action::Copy) => ctx.copy_text(text),
        Some(Action::CopyName) => ctx.copy_text(name.to_owned()),
        Some(Action::Paste) if editable => {
            let clipboard = clipboard.unwrap_or_default();
            match paste(&clipboard) {
                Ok(pasted) => new = Some(pasted),
                Err(_) => cannot_paste(&ctx, name, &clipboard),
            }
        }
        Some(Action::Reset) if editable => new = default.cloned(),
        Some(Action::Favourite) => details_view::toggle_favourite(&ctx, name),
        _ => {}
    }
    // In Details, as Unreal's: a star to make it a favourite (an array's
    // element can't be one on its own).
    let favourite = details_view::favourite_of(&ctx, name).filter(|_| in_section);
    if let Some(favourite) = favourite {
        favourite_star(ui, id, rect, favourite, name);
    }
    let at = ui.input(|i| i.pointer.secondary_clicked().then(|| i.pointer.interact_pos()).flatten());
    let at = at.filter(|_| !unseen && ui.rect_contains_pointer(rect));
    let differs = default.is_some_and(|d| d != value);
    let mut entries = vec![
        Entry { icon: icons::COPY, label: "Copy", action: Action::Copy, enabled: true, hint: "Copy this value to the clipboard", why_not: "" },
        Entry { icon: icons::CLIPBOARD_TEXT, label: "Paste", action: Action::Paste, enabled: editable, hint: "Paste the clipboard's value here", why_not: "Can't be changed now" },
        Entry { icon: icons::TEXT_AA, label: "Copy Name", action: Action::CopyName, enabled: true, hint: "Copy this setting's name", why_not: "" },
        Entry {
            icon: icons::ARROW_COUNTER_CLOCKWISE,
            label: "Reset to Default",
            action: Action::Reset,
            enabled: editable && differs,
            hint: "Back to its default value",
            why_not: if editable { "It has its default value" } else { "Can't be changed now" },
        },
    ];
    if let Some(favourite) = favourite {
        let (label, hint) = favourite_words(favourite);
        entries.push(Entry { icon: icons::PUSH_PIN, label, action: Action::Favourite, enabled: true, hint, why_not: "" });
    }
    menu(ui, id, (name, false), at, rect.left_bottom(), &entries);
    new
}

/// The words for pinning a row or no longer (Unreal's Add to Favorites /
/// Remove from Favorites): the menu entry and its tooltip.
fn favourite_words(favourite: bool) -> (&'static str, &'static str) {
    if favourite {
        ("Unpin", "Take this setting out of Pinned")
    } else {
        ("Pin", "Show this setting in Pinned, at the top")
    }
}

/// The pin of a row in Properties, left of its name (Unreal's favourite star):
/// lit on a pinned row, shown dim while the row is hovered, clicked to pin
/// or unpin it.
fn favourite_star(ui: &egui::Ui, id: egui::Id, rect: egui::Rect, favourite: bool, name: &str) {
    // In the indent left of the row's name.
    let star = egui::Rect::from_center_size(egui::pos2(rect.left() - STAR_LEFT, rect.center().y), egui::vec2(12.0, 13.0));
    let response = ui.interact(star, id.with("favourite star"), egui::Sense::click());
    let colour = if response.hovered() {
        theme::TEXT
    } else if favourite {
        FAVORITE
    } else {
        theme::TEXT_DIM
    };
    if favourite || response.hovered() || ui.rect_contains_pointer(rect.union(star)) {
        let font = egui::FontId::proportional(10.0);
        ui.painter().text(star.center(), egui::Align2::CENTER_CENTER, icons::PUSH_PIN, font, colour);
    }
    if response.on_hover_text(favourite_words(favourite).1).clicked() {
        details_view::toggle_favourite(ui.ctx(), name);
    }
}

/// How far left of a row's name its star's middle is, in the section's indent.
pub(crate) const STAR_LEFT: f32 = 8.0;

/// A pinned row's pin, amber.
const FAVORITE: egui::Color32 = theme::PINNED;

/// Before a section's rows: gives its id for [`end_section`], and starts its
/// Paste All if that was chosen.
pub fn begin_section(ui: &egui::Ui, title: &str) -> egui::Id {
    with(ui.ctx(), |s| {
        // A kind of data may be called as a section of Properties is.
        let id = match s.panel {
            "" => egui::Id::new(("details section", title)),
            panel => egui::Id::new(("details section", panel, title)),
        };
        s.rows.clear();
        s.pasted = 0;
        s.pasting = match (s.doing, &s.clipboard) {
            (Some((on, Action::PasteAll)), clipboard) if on == id => Some(section_lines(clipboard.as_deref().unwrap_or(""))),
            _ => None,
        };
        id
    })
}

/// After a section's rows, `header` being its title: does Copy All, says if
/// nothing could be pasted, and opens its menu on a right-click on the title.
pub fn end_section(ui: &egui::Ui, id: egui::Id, title: &str, header: &egui::Response) {
    end_section_with(ui, id, title, header, None);
}

/// [`end_section`] for a section that's something the object has (a game component),
/// its menu also having **Remove Component** (as Unreal's components tree's Delete),
/// greyed out unless `removable` (while playing). Gives true in the frame after it was
/// chosen: the section's caller takes it away.
pub fn end_section_removable(ui: &egui::Ui, id: egui::Id, title: &str, header: &egui::Response, removable: bool) -> bool {
    end_section_with(ui, id, title, header, Some(removable)) == Some(Action::Remove)
}

/// [`end_section`], with Remove Component in its menu where `removable` is given (on
/// or greyed out); gives what was chosen in the menu last frame.
fn end_section_with(ui: &egui::Ui, id: egui::Id, title: &str, header: &egui::Response, removable: Option<bool>) -> Option<Action> {
    let ctx = ui.ctx().clone();
    let (rows, pasting, pasted, doing) = with(&ctx, |s| {
        let doing = s.doing.filter(|(on, _)| *on == id).map(|(_, action)| action);
        (std::mem::take(&mut s.rows), s.pasting.take(), s.pasted, doing)
    });
    if pasting.is_some() && pasted == 0 {
        let clipboard = with(&ctx, |s| s.clipboard.clone()).unwrap_or_default();
        cannot_paste(&ctx, title, &clipboard);
    }
    if doing == Some(Action::CopyAll) {
        ctx.copy_text(section_text(&rows));
    }
    if with(&ctx, |s| s.scroll_to.as_deref() == Some(title)) {
        header.scroll_to_me(Some(egui::Align::Min));
    }
    let at = header.secondary_clicked().then(|| ctx.input(|i| i.pointer.interact_pos())).flatten();
    let mut entries = vec![
        Entry {
            icon: icons::COPY,
            label: "Copy All",
            action: Action::CopyAll,
            enabled: !rows.is_empty(),
            hint: "Copy every value in this section to the clipboard",
            why_not: "Open the section to copy its values",
        },
        Entry {
            icon: icons::CLIPBOARD_TEXT,
            label: "Paste All",
            action: Action::PasteAll,
            enabled: !rows.is_empty(),
            hint: "Paste the clipboard's values into this section, by name",
            why_not: "Open the section to paste into it",
        },
    ];
    if let Some(removable) = removable {
        entries.push(Entry {
            icon: icons::TRASH,
            label: "Remove Component",
            action: Action::Remove,
            enabled: removable,
            hint: "Take this component off the object",
            why_not: "Not while playing",
        });
    }
    menu(ui, id, (title, true), at, header.rect.left_bottom(), &entries);
    doing
}

/// A line of the menu.
struct Entry<'a> {
    icon: &'a str,
    label: &'a str,
    action: Action,
    enabled: bool,
    hint: &'a str,
    why_not: &'a str,
}

/// Opens the menu of `id` at `at` (a right-click), or at `fallback` when it's
/// asked for by `name` (and whether it's a section's); draws it while it's open, as egui draws a right-click menu,
/// until something is chosen, a click lands elsewhere or Esc is pressed.
fn menu(ui: &egui::Ui, id: egui::Id, name: (&str, bool), at: Option<egui::Pos2>, fallback: egui::Pos2, entries: &[Entry]) {
    let ctx = ui.ctx().clone();
    let open = with(&ctx, |s| {
        if let Some(pos) = at {
            s.open = Some((id, pos));
        } else if s.open_named.as_ref().is_some_and(|(n, section)| (n.as_str(), *section) == name) {
            s.open_named = None;
            s.open = Some((id, fallback));
        }
        s.open.filter(|(on, _)| *on == id).map(|(_, pos)| pos)
    });
    let Some(pos) = open else { return };
    let shown = egui::Area::new(id.with("menu"))
        .kind(egui::UiKind::Menu)
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .constrain(true)
        .show(&ctx, |ui| {
            theme::menu_style(ui.style_mut());
            egui::Frame::menu(ui.style())
                .show(ui, |ui| {
                    ui.set_min_width(200.0);
                    let layout = egui::Layout::top_down_justified(egui::Align::LEFT);
                    ui.with_layout(layout, |ui| {
                        let mut chosen = None;
                        for entry in entries {
                            let line = theme::menu_line(ui, entry.icon, entry.label, "", entry.enabled, entry.why_not);
                            let line = if entry.enabled { line.on_hover_text(entry.hint) } else { line };
                            if line.clicked() {
                                chosen = Some(entry.action);
                            }
                        }
                        chosen
                    })
                    .inner
                })
                .inner
        });
    let inside = ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| shown.response.rect.contains(p));
    let away = at.is_none() && ctx.input(|i| i.pointer.any_pressed()) && !inside;
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if let Some(action) = shown.inner {
        let now = ctx.cumulative_pass_nr();
        with(&ctx, |s| (s.chosen, s.chosen_in, s.open) = (Some((id, action)), (s.panel, now), None));
        ctx.request_repaint();
    } else if away || escape {
        with(&ctx, |s| s.open = None);
    }
}

/// Chooses `action` in the menu that's open, as a click on it would (tests).
#[cfg(test)]
pub(crate) fn choose_in_open_menu(ctx: &egui::Context, action: Action) {
    with(ctx, |s| (s.chosen, s.chosen_in) = (s.open.take().map(|(id, _)| (id, action)), (s.panel, 0)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_go_to_the_clipboard_as_text_and_back() {
        assert_eq!(value_text(&1.5f32), "1.5");
        assert_eq!(value_text(&[1.0f32, 2.0, 0.5]), "(1.0,2.0,0.5)");
        assert_eq!(value_text(&"Door".to_owned()), "\"Door\"");
        assert_eq!(value_from_text::<[f32; 3]>(" (1.0,2.0,0.5)\n"), Some([1.0, 2.0, 0.5]));
        assert_eq!(value_from_text::<f32>("2"), Some(2.0));
        assert_eq!(value_from_text::<bool>("true"), Some(true));
        assert_eq!(value_from_text::<String>("\"Door\""), Some("Door".to_owned()));
        assert_eq!(value_from_text::<String>("Front door"), Some("Front door".to_owned()), "words as words");
        let picture = Some("textures/wall.png".to_owned());
        assert_eq!(value_from_text::<Option<String>>(&value_text(&picture)), Some(picture.clone()));
        assert_eq!(value_from_text::<Option<String>>("textures/wall.png"), Some(picture), "a plain path");
        assert_eq!(value_from_text::<Option<String>>("None"), Some(None));
        assert_eq!(value_from_text::<f32>("Door"), None);
        assert_eq!(value_from_text::<[f32; 3]>("1.0"), None);
    }

    #[test]
    fn a_section_is_copied_as_name_value_lines() {
        let rows = vec![("Mass".to_owned(), "2.0".to_owned()), ("Hit sound".to_owned(), "\"a=b\"".to_owned())];
        let text = section_text(&rows);
        assert_eq!(text, "Mass=2.0\nHit sound=\"a=b\"");
        assert_eq!(section_lines(&text), rows);
        assert_eq!(section_lines("junk\n=3\n Mass = 4.0 \r\n"), vec![("Mass".to_owned(), "4.0".to_owned())]);
    }

    /// What a test section holds: a value of each kind, Location greyed out.
    struct Values {
        mass: f32,
        place: [f32; 3],
        name: String,
    }

    #[derive(Default)]
    struct Out {
        texts: Vec<(String, egui::Pos2)>,
        copied: Vec<String>,
        failed: Option<String>,
    }

    /// One frame of a section called Physics with three rows, as Details draws
    /// them; `clipboard` is what a paste would read.
    fn frame(ctx: &egui::Context, v: &mut Values, events: Vec<egui::Event>, clipboard: &str) -> Out {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let mut failed = None;
        let output = ctx.run(input, |ctx| {
            start_frame(ctx, || Some(clipboard.to_owned()));
            egui::CentralPanel::default().show(ctx, |ui| {
                let id = begin_section(ui, "Physics");
                let header = theme::section(ui, "Physics", |ui| {
                    egui::Grid::new("rows").num_columns(2).show(ui, |ui| {
                        let wide = |r: egui::Rect| r.expand2(egui::vec2(0.0, 2.0)).union(egui::Rect::from_min_size(r.min, egui::vec2(400.0, 1.0)));
                        let label = ui.label("Mass");
                        ui.add(egui::DragValue::new(&mut v.mass));
                        ui.end_row();
                        if let Some(new) = row(ui, "Mass", wide(label.rect), &v.mass, Some(&1.0), true) {
                            v.mass = new;
                        }
                        let label = ui.label("Location");
                        ui.add_enabled(false, egui::DragValue::new(&mut v.place[0]));
                        ui.end_row();
                        if let Some(new) = row(ui, "Location", wide(label.rect), &v.place, Some(&[0.0; 3]), false) {
                            v.place = new;
                        }
                        let label = ui.label("Name");
                        ui.text_edit_singleline(&mut v.name);
                        ui.end_row();
                        if let Some(new) = row(ui, "Name", wide(label.rect), &v.name, Some(&String::new()), true) {
                            v.name = new;
                        }
                    });
                });
                end_section(ui, id, "Physics", &header);
            });
            failed = end_frame(ctx);
        });
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0)),
                _ => None,
            })
            .collect();
        let copied = output
            .platform_output
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            })
            .collect();
        Out { texts, copied, failed }
    }

    fn at(out: &Out, text: &str) -> egui::Pos2 {
        out.texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} not shown: {:?}", out.texts)).1
    }

    fn shown(out: &Out, text: &str) -> bool {
        out.texts.iter().any(|(t, _)| t == text)
    }

    /// Moves to `pos` and clicks `button` there, then draws one more frame (where
    /// what was chosen is done); gives what those frames copied and said.
    fn click(ctx: &egui::Context, v: &mut Values, pos: egui::Pos2, button: egui::PointerButton, clipboard: &str) -> Out {
        let press = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        let mut all = Out::default();
        for events in [vec![egui::Event::PointerMoved(pos)], vec![press(true)], vec![press(false)], vec![]] {
            let out = frame(ctx, v, events, clipboard);
            all.copied.extend(out.copied);
            all.failed = all.failed.or(out.failed);
            all.texts = out.texts;
        }
        all
    }

    fn context() -> (egui::Context, Values) {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        (ctx, Values { mass: 2.0, place: [0.0, 1.0, 0.0], name: "Crate".to_owned() })
    }

    #[test]
    fn right_click_on_a_row_copies_pastes_and_resets_it() {
        use egui::PointerButton::{Primary, Secondary};
        let (ctx, mut v) = context();
        let first = (0..2).map(|_| frame(&ctx, &mut v, vec![], "")).last().unwrap();
        assert!(!shown(&first, "Copy Name"), "closed until a right-click");

        // A right-click on the row's name opens its menu, as Unreal's.
        let menu = click(&ctx, &mut v, at(&first, "Mass"), Secondary, "");
        for entry in ["Copy", "Paste", "Copy Name", "Reset to Default"] {
            assert!(shown(&menu, entry), "{entry} in the menu: {:?}", menu.texts);
        }
        let copied = click(&ctx, &mut v, at(&menu, "Copy"), Primary, "");
        assert_eq!(copied.copied, vec!["2.0".to_owned()]);
        assert!(!shown(&copied, "Copy Name"), "closed after choosing");

        // Paste: the clipboard's text, as the value.
        let menu = click(&ctx, &mut v, at(&first, "Mass"), Secondary, "");
        let pasted = click(&ctx, &mut v, at(&menu, "Paste"), Primary, "5.5");
        assert_eq!((v.mass, pasted.failed), (5.5, None));
        // Text that isn't a number: a toast, and the value stays.
        let menu = click(&ctx, &mut v, at(&first, "Mass"), Secondary, "");
        let refused = click(&ctx, &mut v, at(&menu, "Paste"), Primary, "Door");
        assert_eq!((v.mass, refused.failed.as_deref()), (5.5, Some("Can't paste \"Door\" into Mass")));
        // Reset to Default.
        let menu = click(&ctx, &mut v, at(&first, "Mass"), Secondary, "");
        click(&ctx, &mut v, at(&menu, "Reset to Default"), Primary, "");
        assert_eq!(v.mass, 1.0);
        // Words are pasted as words, and the name copied.
        let menu = click(&ctx, &mut v, at(&first, "Name"), Secondary, "");
        click(&ctx, &mut v, at(&menu, "Paste"), Primary, "Front door");
        assert_eq!(v.name, "Front door");
        let menu = click(&ctx, &mut v, at(&first, "Name"), Secondary, "");
        let name = click(&ctx, &mut v, at(&menu, "Copy Name"), Primary, "");
        assert_eq!(name.copied, vec!["Name".to_owned()]);

        // A greyed-out row can be copied, but not pasted into or reset.
        let menu = click(&ctx, &mut v, at(&first, "Location"), Secondary, "");
        let still = click(&ctx, &mut v, at(&menu, "Paste"), Primary, "(5.0,5.0,5.0)");
        assert_eq!(v.place, [0.0, 1.0, 0.0]);
        assert!(shown(&still, "Copy Name"), "a greyed-out entry doesn't close the menu");
        let copied = click(&ctx, &mut v, at(&still, "Copy"), Primary, "");
        assert_eq!(copied.copied, vec!["(0.0,1.0,0.0)".to_owned()]);

        // A click elsewhere closes it.
        let menu = click(&ctx, &mut v, at(&first, "Mass"), Secondary, "");
        assert!(shown(&menu, "Copy Name"));
        let away = click(&ctx, &mut v, egui::pos2(700.0, 500.0), Primary, "");
        assert!(!shown(&away, "Copy Name"));
    }

    #[test]
    fn right_click_on_a_section_copies_and_pastes_all_of_it() {
        use egui::PointerButton::{Primary, Secondary};
        let (ctx, mut v) = context();
        let first = (0..2).map(|_| frame(&ctx, &mut v, vec![], "")).last().unwrap();
        let menu = click(&ctx, &mut v, at(&first, "PHYSICS"), Secondary, "");
        assert!(shown(&menu, "Copy All") && shown(&menu, "Paste All"), "{:?}", menu.texts);
        assert!(!shown(&menu, "Reset to Default"), "the section's own menu, not a row's");
        let copied = click(&ctx, &mut v, at(&menu, "Copy All"), Primary, "");
        let all = "Mass=2.0\nLocation=(0.0,1.0,0.0)\nName=\"Crate\"";
        assert_eq!(copied.copied, vec![all.to_owned()]);

        // Into another object's: by name, the greyed-out row left alone.
        v = Values { mass: 9.0, place: [3.0; 3], name: "Box".to_owned() };
        let menu = click(&ctx, &mut v, at(&first, "PHYSICS"), Secondary, "");
        let pasted = click(&ctx, &mut v, at(&menu, "Paste All"), Primary, "Location=(7.0,7.0,7.0)\nName=Lid\nMass=2.0");
        assert_eq!((v.mass, v.place, v.name.as_str(), pasted.failed), (2.0, [3.0; 3], "Lid", None));
        // Nothing that fits: a toast.
        let menu = click(&ctx, &mut v, at(&first, "PHYSICS"), Secondary, "");
        let refused = click(&ctx, &mut v, at(&menu, "Paste All"), Primary, "Colour=red");
        assert_eq!(refused.failed.as_deref(), Some("Can't paste \"Colour=red\" into Physics"));
        assert_eq!(v.mass, 2.0);
    }

    #[test]
    fn a_row_drawn_unseen_to_be_counted_is_not_copied_with_its_section() {
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 20.0));
        let mut copied = Vec::new();
        for _ in 0..2 {
            // Copy All chosen on the section, done in the next frame.
            with(&ctx, |s| s.chosen = Some((egui::Id::new(("details section", "Physics")), Action::CopyAll)));
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                start_frame(ctx, || None);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let id = begin_section(ui, "Physics");
                    let header = ui.label("Physics");
                    let unseen = ui.new_child(egui::UiBuilder::new().invisible());
                    row(&unseen, "Mass", rect, &2.0f32, Some(&1.0), true);
                    row(ui, "Name", rect, &"Crate".to_owned(), Some(&String::new()), true);
                    end_section(ui, id, "Physics", &header);
                });
                end_frame(ctx);
            });
            copied = output
                .platform_output
                .commands
                .iter()
                .filter_map(|c| match c {
                    egui::OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                })
                .collect();
        }
        assert_eq!(copied, vec!["Name=\"Crate\"".to_owned()]);
    }

    /// A section asked for (`--properties-scroll`) is scrolled to the top of its panel.
    #[test]
    fn a_section_can_be_scrolled_to_for_screenshots() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let titles: Vec<String> = (0..30).map(|i| format!("Section {i}")).collect();
        let draw = |ctx: &egui::Context| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0))), ..Default::default() };
            let mut top = None;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        for title in &titles {
                            let id = begin_section(ui, title);
                            let header = theme::section(ui, title, |ui| drop(ui.label("A row")));
                            end_section(ui, id, title, &header);
                            if title == "Section 20" {
                                top = Some(header.rect.top());
                            }
                        }
                    });
                });
            });
            top.unwrap()
        };
        assert!(draw(&ctx) > 300.0, "below the panel at first");
        scroll_to_section(&ctx, "Section 20");
        // Scrolling there takes egui a moment (a frame is a 60th of a second here).
        for _ in 0..60 {
            draw(&ctx);
        }
        assert!(draw(&ctx) < 40.0, "at its top");
    }

    #[test]
    fn a_menu_can_be_opened_by_name_for_screenshots() {
        let (ctx, mut v) = context();
        open_menu_of(&ctx, "Mass");
        let out = (0..2).map(|_| frame(&ctx, &mut v, vec![], "")).last().unwrap();
        assert!(shown(&out, "Reset to Default"), "{:?}", out.texts);
        choose_in_open_menu(&ctx, Action::Copy);
        let out = frame(&ctx, &mut v, vec![], "");
        assert_eq!(out.copied, vec!["2.0".to_owned()]);
    }
}
