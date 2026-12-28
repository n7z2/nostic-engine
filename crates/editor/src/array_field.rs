//! Arrays in Details, as Unreal 5.8's (`SPropertyEditorArray` and its element
//! rows), in our own words (rule 15): the array's row says how many there are
//! (**N items**, Unreal's "N Array elements") with **+** (add one at the end)
//! and a bin (remove all), and folds open to a row per element, **[0]**,
//! **[1]**... (Unreal's "[0]"), each with its own value, a
//! dropdown (**Insert**, **Delete**, **Duplicate**) and a handle to drag it to
//! another place; an array of structs' elements fold, their members' rows under
//! them ([`array_of_folded`]). Right-click on the array's row or an element's is Details' own
//! menu (`property_menu`: Copy, Paste, Copy Name, Reset to Default); the
//! array takes part in its section's Copy All and Paste All as one value.
//!
//! An array is edited like any value of Details: the edit is undone with Ctrl+Z
//! and goes to the other selected objects (`details::copy_changes_to`). What's
//! temporary ends by itself: a drag ends when the mouse button is let go or on
//! Esc (egui's drag and drop, wherever the mouse is), and an element's dropdown
//! is a real egui popup, closed by a click elsewhere or Esc, and by
//! [`end_array_menus`] after the panels when its row wasn't drawn (Details
//! closed, its section folded or hidden by a search).

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use serde::{de::DeserializeOwned, Serialize};

use crate::{
    details::{row_indent, row_rect},
    property_menu::{self, RowValue},
    theme::{self, icons},
};

/// An array's element as its row copies and pastes it ([`RowValue`]), and the whole
/// array as its own row does: as the level's files keep a list (`[1.0,2.0]`) for any
/// value they keep, or by what the element is (a game component's struct).
pub(crate) trait Element: RowValue {
    /// The elements `items` as clipboard text.
    fn items_text(items: &[Self]) -> String;
    /// `text` read as elements of the same kind as `like`, if it's a list of them.
    fn read_items(like: &Self, text: &str) -> Option<Vec<Self>>;
}

impl<T: Serialize + DeserializeOwned + Clone + PartialEq> Element for T {
    fn items_text(items: &[Self]) -> String {
        ron::to_string(items).unwrap_or_default()
    }

    fn read_items(_: &Self, text: &str) -> Option<Vec<Self>> {
        property_menu::value_from_text(text)
    }
}

/// An array's elements (or a map's entries), as its own row copies and pastes them;
/// `new` is what an element is, for reading them.
#[derive(Clone)]
pub(crate) struct Whole<T> {
    pub items: Vec<T>,
    pub new: T,
}

impl<T: PartialEq> PartialEq for Whole<T> {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

impl<T: Element> RowValue for Whole<T> {
    fn clipboard_text(&self) -> String {
        T::items_text(&self.items)
    }

    fn from_clipboard(&self, text: &str) -> Option<Self> {
        Some(Whole { items: T::read_items(&self.new, text)?, new: self.new.clone() })
    }
}

/// What's done to an array, from its row or an element's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    /// **+**: a new element at the end.
    Add,
    /// The bin: no elements.
    Empty,
    /// A new element before this one.
    Insert(usize),
    Delete(usize),
    /// A copy of it, after it.
    Duplicate(usize),
    /// Dragged by its handle from `from` to before what's at `to` (the number of
    /// elements: the end).
    Move { from: usize, to: usize },
}

/// Does `edit` to `items`, `new` being what a new element is. Gives false where
/// it does nothing (an element that isn't there, a move to where it is).
pub(crate) fn apply<T: Clone>(items: &mut Vec<T>, edit: Edit, new: &T) -> bool {
    let len = items.len();
    match edit {
        Edit::Add => items.push(new.clone()),
        Edit::Empty if len > 0 => items.clear(),
        Edit::Insert(i) if i <= len => items.insert(i, new.clone()),
        Edit::Delete(i) if i < len => drop(items.remove(i)),
        Edit::Duplicate(i) if i < len => items.insert(i + 1, items[i].clone()),
        Edit::Move { from, to } if from < len && to <= len && to != from && to != from + 1 => {
            let item = items.remove(from);
            items.insert(if to > from { to - 1 } else { to }, item);
        }
        _ => return false,
    }
    true
}

/// An array's row in Details.
pub(crate) struct Array<'a, T> {
    /// Tells arrays apart (their ids, `--properties-item-menu`).
    pub id: &'a str,
    /// Whose array it is (the object shown), in its rows' ids: what's typed into
    /// one object's element never lands on another's.
    pub of: egui::Id,
    /// Its name, and its line in Copy All.
    pub label: &'a str,
    /// The name's tooltip.
    pub hint: &'a str,
    /// False to grey it out, its rows and its elements (a class field whose
    /// edit condition isn't met, Unreal's `EditCondition`).
    pub enabled: bool,
    /// What Reset to Default puts back.
    pub default: &'a [T],
    /// What **+** and **Insert** add, and an element's Reset to Default.
    pub new: T,
    /// Keeps a pasted element (or each of a pasted array) within the field's
    /// limits (a class field's `ClampMin` / `ClampMax`); none for no limits.
    pub within: Option<&'a dyn Fn(T) -> T>,
}

/// What's dragged by an element's handle.
#[derive(Clone, Debug)]
struct Dragged {
    array: egui::Id,
    from: usize,
}

/// Whether an element is being dragged: Esc then only gives up the drag (egui
/// takes it), so the editor's keys wait (`menu::note_open_menus`), as for a menu.
pub fn is_dragging(ctx: &egui::Context) -> bool {
    egui::DragAndDrop::has_payload_of_type::<Dragged>(ctx)
}

/// The id of the array called `name` of `of`.
pub(crate) fn array_id(name: &str, of: egui::Id) -> egui::Id {
    egui::Id::new(("details array", name, of))
}

/// The name of element `i`, its index as game code counts (Unreal's "[0]").
pub(crate) fn element_name(i: usize) -> String {
    format!("[{i}]")
}

/// How many elements an array has, as its row says it: "3 items", "1 item".
pub(crate) fn count_text(count: usize) -> String {
    match count {
        1 => "1 item".to_owned(),
        n => format!("{n} items"),
    }
}

/// The array `items` as rows of a two-column grid (`details::grid`): its own row,
/// then, while it's open, a row per element drawn by `element` (given the
/// element's own id). Gives true if it changed.
pub(crate) fn array<T: Element>(ui: &mut egui::Ui, array: Array<T>, items: &mut Vec<T>, element: impl FnMut(&mut egui::Ui, egui::Id, &mut T)) -> bool {
    array_with_children(ui, array, items, element, |_, _, _| {})
}

/// [`array`] whose elements have rows of their own under them, drawn by
/// `children` after each element's row (given its id), as Unreal shows a
/// struct's members under its element: a camera's Post Process Materials show
/// each shader's settings. They're part of the element: copied, pasted and
/// reset with it.
pub(crate) fn array_with_children<T: Element>(
    ui: &mut egui::Ui,
    array: Array<T>,
    items: &mut Vec<T>,
    element: impl FnMut(&mut egui::Ui, egui::Id, &mut T),
    mut children: impl FnMut(&mut egui::Ui, egui::Id, &mut T),
) -> bool {
    elements(ui, array, items, element, |ui, id, _, item| children(ui, id, item), false)
}

/// [`array_with_children`] whose elements fold, as Unreal's array of structs: a fold
/// arrow before each element's name, its rows (drawn by `children`, given its id and
/// place) under it only while it's unfolded. Folded or not for every object, as the
/// array.
pub(crate) fn array_of_folded<T: Element>(
    ui: &mut egui::Ui,
    array: Array<T>,
    items: &mut Vec<T>,
    element: impl FnMut(&mut egui::Ui, egui::Id, &mut T),
    children: impl FnMut(&mut egui::Ui, egui::Id, usize, &mut T),
) -> bool {
    elements(ui, array, items, element, children, true)
}

/// How far the rows under a folded element ([`array_of_folded`]) are indented past
/// the array's own name: as far as the element's name, past its handle and fold arrow.
pub(crate) const FOLDED_ELEMENT_INDENT: f32 = 47.0;

/// The id of whether element `index` of the array called `name` is unfolded
/// ([`array_of_folded`]).
pub(crate) fn element_open_id(name: &str, index: usize) -> egui::Id {
    egui::Id::new(("details array element open", name, index))
}

fn elements<T: Element>(
    ui: &mut egui::Ui,
    array: Array<T>,
    items: &mut Vec<T>,
    mut element: impl FnMut(&mut egui::Ui, egui::Id, &mut T),
    mut children: impl FnMut(&mut egui::Ui, egui::Id, usize, &mut T),
    folds: bool,
) -> bool {
    let before = items.clone();
    // The same array in Details' Favorites section has its own (`details_view`).
    let id = crate::details_view::scoped(ui.ctx(), array_id(array.id, array.of));
    // Folded or not for every object, as a section.
    let open_id = egui::Id::new(("details array open", array.id));
    let mut open = ui.data(|d| d.get_temp(open_id)).unwrap_or(true);
    // A grid shown for the first time is drawn greyed and unseen once, to be
    // measured (`details::field_row`).
    let editable = array.enabled && (ui.is_enabled() || ui.is_sizing_pass());
    let enabled = array.enabled;
    let mut edits = Vec::new();

    // The array's row: ▾ Name | N items  +  bin  ↺
    // The fold arrow works where it's greyed out too.
    // Indented where the array is a struct's field (`details::indented`).
    let indent = row_indent(ui.ctx());
    let name = cell(ui, true, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if indent > 0.0 {
            ui.add_space(indent);
        }
        // As Unreal's: the arrow only where there's something to unfold.
        let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        let colour = if items.is_empty() { egui::Color32::TRANSPARENT } else { theme::TEXT_DIM };
        let arrow = egui::Button::new(egui::RichText::new(caret).size(11.0).color(colour)).frame(false);
        let arrow = ui.add_enabled(!items.is_empty(), arrow);
        if arrow.on_hover_text(if open { "Fold" } else { "Unfold" }).clicked() {
            open = !open;
        }
        let label = ui.add_enabled(enabled, egui::Label::new(array.label));
        if !array.hint.is_empty() {
            label.on_hover_text(array.hint).on_disabled_hover_text(array.hint);
        }
    }).response;
    let cells = cell(ui, enabled, |ui| {
        // Cut short with … where the panel is narrow, so its buttons stay on it.
        let count = count_text(items.len());
        let reset = if items.as_slice() != array.default { RESET_WIDTH } else { 0.0 };
        let buttons = 2.0 * 18.0 + reset + 3.0 * ui.spacing().item_spacing.x;
        let room = ui.clip_rect().right() - ui.cursor().min.x - buttons;
        let font = egui::TextStyle::Body.resolve(ui.style());
        let shown = theme::fitted(ui, &count, font, theme::TEXT_DIM, room.max(24.0), 1);
        let cut = shown.text() != count;
        let label = ui.label(shown);
        if cut {
            label.on_hover_text(count);
        }
        if small_icon(ui, id.with("add"), icons::PLUS, "Add an item at the end", true).clicked() {
            edits.push(Edit::Add);
            open = true;
        }
        if small_icon(ui, id.with("empty"), icons::TRASH, "Remove all items", !items.is_empty()).clicked() {
            edits.push(Edit::Empty);
        }
        if items.as_slice() != array.default {
            let arrow = egui::RichText::new(icons::ARROW_COUNTER_CLOCKWISE).size(12.0).color(theme::TEXT_DIM);
            if ui.add(egui::Button::new(arrow).frame(false)).on_hover_text("Reset to Default").clicked() {
                *items = array.default.to_vec();
            }
        }
    }).response;
    ui.end_row();
    let rect = row_rect(ui, name.rect.union(cells.rect));
    let default = array.default.to_vec();
    let (whole, usual) = (Whole { items: items.clone(), new: array.new.clone() }, Whole { items: default.clone(), new: array.new.clone() });
    if let Some(Whole { items: new, .. }) = property_menu::row_with_id(ui, id, array.label, rect, &whole, Some(&usual), editable, true) {
        // A paste kept within the limits; Reset to Default as the default is.
        *items = match array.within {
            Some(within) if new != default => new.into_iter().map(within).collect(),
            _ => new,
        };
    }

    if open {
        let dragged = egui::DragAndDrop::payload::<Dragged>(ui.ctx()).filter(|d| d.array == id && editable);
        let pointer = ui.ctx().pointer_latest_pos();
        let mut drop_at = None;
        for i in 0..items.len() {
            let row = id.with(("element", i));
            let shown = element_name(i);
            let open_id = element_open_id(array.id, i);
            let mut unfolded = folds && ui.data(|d| d.get_temp(open_id)).unwrap_or(false);
            // Indented under the array's name, the drag handle before it.
            let name = cell(ui, enabled, |ui| {
                ui.add_space(14.0 + indent);
                let size = egui::vec2(12.0, ui.spacing().interact_size.y);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let sense = if editable { egui::Sense::drag() } else { egui::Sense::hover() };
                let handle = ui.interact(rect, row.with("handle"), sense);
                let colour = if handle.hovered() || handle.dragged() { theme::TEXT } else { theme::TEXT_DIM };
                let font = egui::FontId::proportional(12.0);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icons::DOTS_SIX_VERTICAL, font, colour);
                if editable {
                    let handle = handle.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text("Drag to move this item");
                    handle.dnd_set_drag_payload(Dragged { array: id, from: i });
                    if handle.dragged() && dragged.is_some() {
                        theme::drag_label(ui, icons::DOTS_SIX_VERTICAL, &shown);
                    }
                }
                if folds {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let caret = if unfolded { icons::CARET_DOWN } else { icons::CARET_RIGHT };
                    let arrow = egui::Button::new(egui::RichText::new(caret).size(11.0).color(theme::TEXT_DIM)).frame(false);
                    if ui.add(arrow).on_hover_text(if unfolded { "Fold" } else { "Unfold" }).clicked() {
                        unfolded = !unfolded;
                        ui.data_mut(|d| d.insert_temp(open_id, unfolded));
                    }
                }
                ui.label(&shown);
            }).response;
            let cells = cell(ui, enabled, |ui| {
                // The element keeps to the panel, leaving room for its dropdown
                // at the right edge (a picker gives way, a text box narrows).
                let clip = ui.clip_rect();
                let menu = ELEMENT_MENU_WIDTH + ui.spacing().item_spacing.x;
                ui.set_clip_rect(clip.with_max_x((clip.right() - menu).max(ui.cursor().min.x)));
                element(ui, row, &mut items[i]);
                ui.set_clip_rect(clip);
                if let Some(edit) = element_menu(ui, row, (array.id, i), editable, ("Insert, delete or duplicate this item", &ARRAY_ITEM_MENU)) {
                    edits.push(edit);
                }
            }).response;
            ui.end_row();
            let rect = row_rect(ui, name.rect.union(cells.rect));
            if let Some(new) = property_menu::row_with_id(ui, row, &shown, rect, &items[i], Some(&array.new), editable, false) {
                items[i] = match array.within {
                    Some(within) if new != array.new => within(new),
                    _ => new,
                };
            }
            // Where a dragged element would go: before this one, or after it
            // over its lower half.
            if let (Some(_), Some(at)) = (&dragged, pointer.filter(|p| rect.contains(*p))) {
                let after = at.y > rect.center().y;
                drop_at = Some(if after { i + 1 } else { i });
                let y = if after { rect.bottom() } else { rect.top() };
                let line = egui::Stroke::new(2.0_f32, theme::ACCENT);
                ui.painter().hline(name.rect.left()..=rect.right(), y, line);
            }
            if !folds || unfolded {
                children(ui, row, i, &mut items[i]);
            }
        }
        let released = ui.input(|i| i.pointer.any_released());
        if let (Some(dragged), Some(to), true) = (dragged, drop_at, released) {
            edits.push(Edit::Move { from: dragged.from, to });
        }
    }
    ui.data_mut(|d| d.insert_temp(open_id, open));
    for edit in edits {
        apply(items, edit, &array.new);
    }
    *items != before
}

/// A cell of the grid: its widgets side by side, greyed out unless `enabled`.
pub(crate) fn cell<R>(ui: &mut egui::Ui, enabled: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    ui.add_enabled_ui(enabled, |ui| ui.horizontal(add).inner)
}

/// A small icon button with its own id, greyed out where not `enabled`.
pub(crate) fn small_icon(ui: &mut egui::Ui, id: egui::Id, icon: &str, hint: &str, enabled: bool) -> egui::Response {
    let size = egui::vec2(18.0, ui.spacing().interact_size.y);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let enabled = enabled && ui.is_enabled();
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, hint));
    let colour = match (enabled, response.hovered()) {
        (false, _) => theme::TEXT_DIM.gamma_multiply(0.5),
        (true, true) => egui::Color32::WHITE,
        (true, false) => theme::TEXT,
    };
    if response.hovered() && enabled {
        ui.painter().rect_filled(rect, 3.0, theme::BG_HOVER);
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(13.0), colour);
    response.on_hover_text(hint)
}

/// Kept in egui's memory: the element dropdown that's open, and whether its row
/// was drawn since [`end_array_menus`] last looked.
#[derive(Clone, Default)]
struct Menus {
    open: Option<egui::Id>,
    drawn: bool,
    /// Open the dropdown of this array's element (screenshots).
    asked: Option<(String, usize)>,
}

fn menus() -> egui::Id {
    egui::Id::new("details array menus")
}

/// Opens the dropdown of element `index` of the array called `id` the next time
/// it's drawn, as a click on it would (screenshots, `--properties-item-menu`).
pub fn open_element_menu_of(ctx: &egui::Context, id: &str, index: usize) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Menus>(menus()).asked = Some((id.to_owned(), index)));
}

/// How wide an element's dropdown button is.
pub(crate) const ELEMENT_MENU_WIDTH: f32 = 20.0;
/// About how wide a row's reset arrow is.
pub(crate) const RESET_WIDTH: f32 = 20.0;

/// An entry of an element's dropdown: its icon, name, tooltip and what it does.
pub(crate) type MenuEntry = (&'static str, &'static str, &'static str, fn(usize) -> Edit);

/// An array element's dropdown: **Insert**, **Delete** and **Duplicate**.
const ARRAY_ITEM_MENU: [MenuEntry; 3] = [
    (icons::PLUS, "Insert", "Insert a new item before this one", Edit::Insert),
    (icons::TRASH, "Delete", "Delete this item", Edit::Delete),
    (icons::COPY, "Duplicate", "Insert a copy of this item after it", Edit::Duplicate),
];

/// An element's dropdown, as Unreal's: a caret opening `entries` (an array's
/// **Insert**, **Delete** and **Duplicate**), `hint` its tooltip, the element being
/// `index` of the array or map called `array`. Gives what was chosen.
pub(crate) fn element_menu(ui: &mut egui::Ui, row: egui::Id, (array, index): (&str, usize), editable: bool, (hint, entries): (&str, &[MenuEntry])) -> Option<Edit> {
    // Not "menu": the right-click menu of the row is `row.with("menu")`.
    let popup = row.with("element dropdown");
    let asked = !ui.is_sizing_pass() && ui.data_mut(|d| {
        let menus = d.get_temp_mut_or_default::<Menus>(menus());
        let asked = menus.asked.as_ref().is_some_and(|(a, i)| a == array && *i == index);
        if asked {
            menus.asked = None;
        }
        asked
    });
    if asked && editable {
        ui.memory_mut(|m| m.open_popup(popup));
    }
    let open = ui.memory(|m| m.is_popup_open(popup));
    let caret = egui::RichText::new(icons::CARET_DOWN).size(11.0);
    let button = egui::Button::new(caret).selected(open);
    let size = egui::vec2(ELEMENT_MENU_WIDTH, ui.spacing().interact_size.y);
    let button = ui.add_enabled_ui(editable, |ui| ui.add_sized(size, button)).inner;
    let button = button.on_hover_text(hint);
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    let mut chosen = None;
    let close = egui::PopupCloseBehavior::CloseOnClickOutside;
    egui::popup::popup_below_widget(ui, popup, &button, close, |ui| {
        theme::menu_style(ui.style_mut());
        ui.set_min_width(170.0);
        let layout = egui::Layout::top_down_justified(egui::Align::LEFT);
        ui.with_layout(layout, |ui| {
            for (icon, label, hint, edit) in entries {
                if theme::menu_line(ui, icon, label, "", true, "").on_hover_text(*hint).clicked() {
                    chosen = Some(edit(index));
                }
            }
        });
    });
    if chosen.is_some() {
        ui.memory_mut(|m| m.close_popup());
    }
    if ui.memory(|m| m.is_popup_open(popup)) {
        ui.data_mut(|d| {
            let menus = d.get_temp_mut_or_default::<Menus>(menus());
            (menus.open, menus.drawn) = (Some(popup), true);
        });
    }
    chosen
}

/// After the panels, the one place an element's dropdown ends by itself: when
/// its row wasn't drawn this frame (Details closed or behind another tab, its
/// section folded, hidden by a search, another object shown), so it never
/// comes back open later.
pub fn end_array_menus(mut contexts: EguiContexts) {
    if let Some(ctx) = contexts.try_ctx_mut() {
        end_if_not_drawn(ctx);
    }
}

/// [`end_array_menus`]'s rule.
pub(crate) fn end_if_not_drawn(ctx: &egui::Context) {
    let drawn = ctx.data_mut(|d| std::mem::take(&mut d.get_temp_mut_or_default::<Menus>(menus()).drawn));
    let Some(popup) = ctx.data(|d| d.get_temp::<Menus>(menus())).and_then(|m| m.open) else { return };
    let still_open = ctx.memory(|m| m.is_popup_open(popup));
    if still_open && !drawn {
        ctx.memory_mut(|m| m.close_popup());
    }
    if !still_open || !drawn {
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Menus>(menus()).open = None);
    }
}

/// A text element (a tag, a class's text) as Unreal's text boxes: what's typed
/// counts on Enter or when the box is left, Esc keeps the old text. Empty shows
/// `empty` greyed ("None" for a tag). `width` is the box's, or none for out to
/// the panel's edge (in a grid of two columns: in one with a third, the box
/// would push it off the panel).
pub(crate) fn text(ui: &mut egui::Ui, id: egui::Id, value: &mut String, empty: &str, width: Option<f32>, clean: impl Fn(&str) -> String) {
    let edit = id.with("text");
    let focused = ui.memory(|m| m.has_focus(edit));
    let mut text: String = if focused { ui.data(|d| d.get_temp(edit)).unwrap_or_else(|| value.clone()) } else { value.clone() };
    // Out to the panel's edge (in an element, its dropdown's room is already
    // left out of the clip: `array`), a little short of it (a grid's cell
    // doesn't know its width until it's drawn).
    let after = 22.0;
    let width = width.unwrap_or_else(|| (ui.clip_rect().right() - ui.cursor().min.x - after).max(60.0));
    let field = egui::TextEdit::singleline(&mut text).id(edit).hint_text(empty).desired_width(width);
    let field = ui.add(field);
    if field.lost_focus() {
        if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            *value = clean(&text);
        }
        ui.data_mut(|d| d.remove::<String>(edit));
    } else if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(edit, text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|t| t.to_string()).collect()
    }

    #[test]
    fn edits_add_insert_delete_duplicate_move_and_empty() {
        let new = String::new();
        let mut tags = words(&["A", "B", "C"]);
        assert!(apply(&mut tags, Edit::Add, &new));
        assert_eq!(tags, words(&["A", "B", "C", ""]));
        assert!(apply(&mut tags, Edit::Delete(3), &new));
        assert!(apply(&mut tags, Edit::Insert(1), &new));
        assert_eq!(tags, words(&["A", "", "B", "C"]));
        assert!(apply(&mut tags, Edit::Delete(1), &new));
        assert!(apply(&mut tags, Edit::Duplicate(1), &new));
        assert_eq!(tags, words(&["A", "B", "B", "C"]));
        assert!(apply(&mut tags, Edit::Delete(2), &new));
        // Dragged down: A to the end; then C to the top.
        assert!(apply(&mut tags, Edit::Move { from: 0, to: 3 }, &new));
        assert_eq!(tags, words(&["B", "C", "A"]));
        assert!(apply(&mut tags, Edit::Move { from: 1, to: 0 }, &new));
        assert_eq!(tags, words(&["C", "B", "A"]));
        // Onto itself, or just after itself: nowhere new.
        assert!(!apply(&mut tags, Edit::Move { from: 1, to: 1 }, &new));
        assert!(!apply(&mut tags, Edit::Move { from: 1, to: 2 }, &new));
        // What isn't there does nothing.
        for edit in [Edit::Delete(3), Edit::Duplicate(3), Edit::Insert(4), Edit::Move { from: 3, to: 0 }, Edit::Move { from: 0, to: 4 }] {
            assert!(!apply(&mut tags, edit, &new), "{edit:?}");
        }
        assert_eq!(tags, words(&["C", "B", "A"]));
        assert!(apply(&mut tags, Edit::Empty, &new));
        assert!(tags.is_empty() && !apply(&mut tags, Edit::Empty, &new));
        assert!(apply(&mut tags, Edit::Insert(0), &new), "into an empty array");
        assert_eq!(element_name(12), "[12]");
        assert_eq!((count_text(0), count_text(1), count_text(3)), ("0 items".into(), "1 item".into(), "3 items".into()));
    }

    /// Draws a Tags array in a grid as Details does; gives each element row's
    /// handle and dropdown, and the array's + and bin.
    struct Drawn {
        add: egui::Pos2,
        empty: egui::Pos2,
        handles: Vec<egui::Pos2>,
        rows: Vec<egui::Rect>,
        carets: Vec<egui::Pos2>,
        boxes: Vec<egui::Pos2>,
        /// The cursor shown.
        cursor: egui::CursorIcon,
    }

    fn draw(ctx: &egui::Context, tags: &mut Vec<String>, events: Vec<egui::Event>, show: bool) -> Drawn {
        draw_with(ctx, tags, events, show, None)
    }

    /// [`draw`], `clipboard` being the system clipboard's text for a paste.
    fn draw_with(ctx: &egui::Context, tags: &mut Vec<String>, events: Vec<egui::Event>, show: bool, clipboard: Option<&str>) -> Drawn {
        let mut drawn = Drawn {
            add: egui::Pos2::ZERO,
            empty: egui::Pos2::ZERO,
            handles: vec![],
            rows: vec![],
            carets: vec![],
            boxes: vec![],
            cursor: egui::CursorIcon::Default,
        };
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 600.0))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if !show {
                    return;
                }
                property_menu::start_frame(ctx, || clipboard.map(str::to_owned));
                egui::Grid::new("tags").num_columns(2).show(ui, |ui| {
                    let row = Array { id: "tags", of: egui::Id::NULL, label: "Tags", hint: "", enabled: true, default: &[], new: String::new(), within: None };
                    array(ui, row, tags, |ui, id, tag| text(ui, id, tag, "None", None, |t| t.trim().to_owned()));
                });
                property_menu::end_frame(ctx);
            });
        });
        drawn.cursor = output.platform_output.cursor_icon;
        let at = |id: egui::Id| ctx.read_response(id).map(|r| r.rect);
        let array = array_id("tags", egui::Id::NULL);
        drawn.add = at(array.with("add")).map_or(egui::Pos2::ZERO, |r| r.center());
        drawn.empty = at(array.with("empty")).map_or(egui::Pos2::ZERO, |r| r.center());
        for i in 0..tags.len() {
            let row = array.with(("element", i));
            if let Some(handle) = at(row.with("handle")) {
                drawn.handles.push(handle.center());
                drawn.rows.push(handle);
            }
            if let Some(field) = at(row.with("text")) {
                drawn.boxes.push(field.center());
                drawn.carets.push(egui::pos2(field.right() + 18.0, field.center().y));
            }
        }
        drawn
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    fn click(ctx: &egui::Context, tags: &mut Vec<String>, at: egui::Pos2) {
        draw(ctx, tags, vec![egui::Event::PointerMoved(at), button(at, true)], true);
        draw(ctx, tags, vec![button(at, false)], true);
        draw(ctx, tags, vec![], true);
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }
    }

    #[test]
    fn an_items_handle_shows_the_hand_that_moves_it() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut tags = words(&["Door", "Old"]);
        draw(&ctx, &mut tags, vec![], true);
        let handle = draw(&ctx, &mut tags, vec![], true).handles[1];
        draw(&ctx, &mut tags, vec![egui::Event::PointerMoved(handle)], true);
        assert_eq!(draw(&ctx, &mut tags, vec![], true).cursor, egui::CursorIcon::Grab);
    }

    #[test]
    fn plus_adds_the_bin_empties_and_a_typed_tag_counts_on_enter() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut tags = words(&["Door"]);
        // The first frame measures the grid.
        draw(&ctx, &mut tags, vec![], true);
        let drawn = draw(&ctx, &mut tags, vec![], true);
        click(&ctx, &mut tags, drawn.add);
        assert_eq!(tags, words(&["Door", ""]), "+ adds an empty one at the end");

        // Typed into the new one: nothing until Enter.
        let drawn = draw(&ctx, &mut tags, vec![], true);
        click(&ctx, &mut tags, drawn.boxes[1]);
        draw(&ctx, &mut tags, vec![egui::Event::Text(" Locked ".into())], true);
        assert_eq!(tags, words(&["Door", ""]), "nothing while typing");
        draw(&ctx, &mut tags, vec![key(egui::Key::Enter)], true);
        draw(&ctx, &mut tags, vec![], true);
        assert_eq!(tags, words(&["Door", "Locked"]));
        // Esc keeps the old text.
        click(&ctx, &mut tags, drawn.boxes[0]);
        draw(&ctx, &mut tags, vec![egui::Event::Text("Window".into())], true);
        draw(&ctx, &mut tags, vec![key(egui::Key::Escape)], true);
        draw(&ctx, &mut tags, vec![], true);
        assert_eq!(tags, words(&["Door", "Locked"]), "Esc keeps it");

        let drawn = draw(&ctx, &mut tags, vec![], true);
        click(&ctx, &mut tags, drawn.empty);
        assert!(tags.is_empty(), "the bin removes all");
    }

    #[test]
    fn the_dropdown_duplicates_and_ends_when_its_row_isnt_drawn() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut tags = words(&["Door", "Old"]);
        draw(&ctx, &mut tags, vec![], true);
        let drawn = draw(&ctx, &mut tags, vec![], true);
        click(&ctx, &mut tags, drawn.carets[0]);
        let popup = array_id("tags", egui::Id::NULL).with(("element", 0usize)).with("element dropdown");
        assert!(ctx.memory(|m| m.is_popup_open(popup)), "its caret opens it");
        end_if_not_drawn(&ctx);
        assert!(ctx.memory(|m| m.is_popup_open(popup)), "drawn: stays");
        // Its entries: the third is Duplicate.
        let menu = ctx.memory(|m| m.area_rect(popup)).expect("the menu on screen");
        let line = egui::pos2(menu.center().x, menu.top() + 6.0 + 24.0 * 2.5);
        click(&ctx, &mut tags, line);
        assert_eq!(tags, words(&["Door", "Door", "Old"]), "Duplicate");
        assert!(!ctx.memory(|m| m.is_popup_open(popup)));

        // Opened, then the panel's not drawn: closed in the one place after the panels.
        open_element_menu_of(&ctx, "tags", 2);
        draw(&ctx, &mut tags, vec![], true);
        let popup = array_id("tags", egui::Id::NULL).with(("element", 2usize)).with("element dropdown");
        assert!(ctx.memory(|m| m.is_popup_open(popup)));
        end_if_not_drawn(&ctx);
        draw(&ctx, &mut tags, vec![], false);
        end_if_not_drawn(&ctx);
        assert!(!ctx.memory(|m| m.is_popup_open(popup)), "not drawn: closed");
        draw(&ctx, &mut tags, vec![], true);
        assert!(!ctx.memory(|m| m.is_popup_open(popup)), "and not open again when it's back");
    }

    #[test]
    fn right_click_pastes_into_the_array_and_an_element_and_resets_one() {
        use property_menu::Action::{Paste, Reset};
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut tags = words(&["Door", "Old"]);
        draw(&ctx, &mut tags, vec![], true);
        let choose = |tags: &mut Vec<String>, row: &str, action, clipboard: Option<&str>| {
            property_menu::open_menu_of(&ctx, row);
            draw(&ctx, tags, vec![], true);
            property_menu::choose_in_open_menu(&ctx, action);
            draw_with(&ctx, tags, vec![], true, clipboard);
        };
        // The whole array, as the level file writes it.
        choose(&mut tags, "Tags", Paste, Some(r#"["Pickup","Item.Tape"]"#));
        assert_eq!(tags, words(&["Pickup", "Item.Tape"]));
        // One element, as words.
        choose(&mut tags, "[1]", Paste, Some("Item.Key"));
        assert_eq!(tags, words(&["Pickup", "Item.Key"]));
        // An element's default is an empty one; the array's, none.
        choose(&mut tags, "[0]", Reset, None);
        assert_eq!(tags, words(&["", "Item.Key"]));
        choose(&mut tags, "Tags", Reset, None);
        assert!(tags.is_empty());
    }

    #[test]
    fn an_element_dragged_by_its_handle_moves() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut tags = words(&["A", "B", "C"]);
        draw(&ctx, &mut tags, vec![], true);
        let drawn = draw(&ctx, &mut tags, vec![], true);
        let (from, below_c) = (drawn.handles[0], egui::pos2(drawn.handles[2].x, drawn.rows[2].bottom() - 2.0));
        draw(&ctx, &mut tags, vec![egui::Event::PointerMoved(from), button(from, true)], true);
        let mut at = from;
        for _ in 0..12 {
            at += (below_c - from) / 12.0;
            draw(&ctx, &mut tags, vec![egui::Event::PointerMoved(at)], true);
        }
        assert_eq!(tags, words(&["A", "B", "C"]), "nothing while dragging");
        assert!(is_dragging(&ctx), "the editor's keys wait");
        draw(&ctx, &mut tags, vec![button(at, false)], true);
        draw(&ctx, &mut tags, vec![], true);
        assert_eq!(tags, words(&["B", "C", "A"]), "dropped under C");
        assert!(egui::DragAndDrop::payload::<Dragged>(&ctx).is_none(), "the drag ended");

        // Esc ends a drag without moving anything.
        let drawn = draw(&ctx, &mut tags, vec![], true);
        let from = drawn.handles[2];
        draw(&ctx, &mut tags, vec![egui::Event::PointerMoved(from), button(from, true)], true);
        let mut at = from;
        for _ in 0..12 {
            at.y -= 4.0;
            draw(&ctx, &mut tags, vec![egui::Event::PointerMoved(at)], true);
        }
        draw(&ctx, &mut tags, vec![key(egui::Key::Escape)], true);
        draw(&ctx, &mut tags, vec![button(at, false)], true);
        assert_eq!(tags, words(&["B", "C", "A"]), "Esc: left where it was");
    }
}
