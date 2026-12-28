//! Maps in Properties, as Unreal 5.8's `TMap` in Details (`SPropertyEditorMap` and its
//! element rows), in our own words (rule 15): the map's row says how many entries it has
//! (**N entries**, Unreal's "N Map elements") with **+** (an entry under its key type's
//! default key) and a bin (remove all), and folds open to a row per entry: its key in the
//! name column, edited there, its value beside it (a struct's value folds, its fields'
//! rows under it), and a dropdown (**Delete**, **Duplicate**). There's no Insert and no
//! drag handle, as in Unreal: a map's entries are in its keys' order. A key that's
//! already used is refused with a message, as Unreal refuses a new entry while one has
//! the default key: + then, a key changed to another entry's, and Duplicate where no
//! free key follows. Right-click on the map's row or an entry's is Properties' own menu
//! (`property_menu`: Copy, Paste, Copy Name, Reset to Default): the whole map as the
//! level writes it, an entry's value (its key kept); the map takes part in its section's
//! Copy All and Paste All as one value. Undone with Ctrl+Z and copied to the others
//! selected as any row of Properties.

use bevy_egui::egui;

use crate::{
    array_field::{self, cell, small_icon, Edit, Element, MenuEntry, Whole, ELEMENT_MENU_WIDTH, RESET_WIDTH},
    details::{row_indent, row_rect},
    property_menu,
    theme::{self, icons},
};

/// A map's entry as its rows edit it: its key and value, copied and pasted as its value
/// ([`property_menu::RowValue`]), the whole map by [`Element`].
pub(crate) trait Entry: Element {
    /// Whether it's under the same key as `other`.
    fn same_key(&self, other: &Self) -> bool;
    /// Its key as a message says it (`"Lamp"`, `3`, `Calm`).
    fn key_text(&self) -> String;
    /// It under the key after its own ("Lamp" → "Lamp 2", 3 → 4, the next variant), as
    /// Duplicate makes a copy; none where there's none.
    fn next_key(&self) -> Option<Self>;
    /// It with `other`'s value, its own key kept (an entry's Paste and Reset to Default).
    fn with_value_of(&self, other: &Self) -> Self;
}

/// A map's row in Properties.
pub(crate) struct MapRow<'a, T> {
    /// Tells maps apart (their ids, `--properties-item-menu`, `--properties-unfold`).
    pub id: &'a str,
    /// Whose map it is (the object shown), in its rows' ids.
    pub of: egui::Id,
    /// Its name, and its line in Copy All.
    pub label: &'a str,
    /// The name's tooltip.
    pub hint: &'a str,
    /// False to grey it out, its rows and its entries (an edit condition not met).
    pub enabled: bool,
    /// What Reset to Default puts back.
    pub default: &'a [T],
    /// What **+** adds: the key type's default key, the value type's default value.
    pub new: T,
    /// Whether its entries fold, their rows under them only while unfolded (a struct's
    /// fields); else they're under each entry always (an enum variant's fields).
    pub folds: bool,
}

/// How many entries a map has, as its row says it: "3 entries", "1 entry".
pub(crate) fn count_text(count: usize) -> String {
    match count {
        1 => "1 entry".to_owned(),
        n => format!("{n} entries"),
    }
}

/// An entry's dropdown: **Delete** and **Duplicate** (a copy under the next free key).
const ENTRY_MENU: [MenuEntry; 2] = [
    (icons::TRASH, "Delete", "Delete this entry", Edit::Delete),
    (icons::COPY, "Duplicate", "Add a copy of this entry under the next free key", Edit::Duplicate),
];

/// Does `edit` (Add, Empty, Delete or Duplicate) to `entries`, `new` being what a new
/// entry is; `label` the map's name. Gives whether it did something, or why it can't: a
/// new entry's key already used, or no free key for a copy.
pub(crate) fn apply<T: Entry>(entries: &mut Vec<T>, edit: Edit, new: &T, label: &str) -> Result<bool, String> {
    let taken = |entries: &[T], entry: &T| entries.iter().any(|other| other.same_key(entry));
    match edit {
        Edit::Add if taken(entries, new) => Err(format!("Can't add to {label}: an entry with the key {} is already there. Change its key first", new.key_text())),
        Edit::Add => {
            entries.push(new.clone());
            Ok(true)
        }
        Edit::Empty if !entries.is_empty() => {
            entries.clear();
            Ok(true)
        }
        Edit::Delete(i) if i < entries.len() => {
            entries.remove(i);
            Ok(true)
        }
        Edit::Duplicate(i) if i < entries.len() => {
            let mut copy = entries[i].next_key();
            // As many tries as there are entries: one of the keys after it is free.
            for _ in 0..=entries.len() {
                match copy {
                    Some(ref under) if taken(entries, under) => copy = under.next_key(),
                    _ => break,
                }
            }
            match copy.filter(|copy| !taken(entries, copy)) {
                Some(copy) => {
                    entries.insert(i + 1, copy);
                    Ok(true)
                }
                None => Err(format!("Can't duplicate {} in {label}: no key after it is free", entries[i].key_text())),
            }
        }
        _ => Ok(false),
    }
}

/// The map `entries` as rows of a grid (`details::grid`): its own row, then, while it's
/// open, a row per entry: `key` draws its key in the name column, `value` its value
/// beside it, `children` the rows under it (given the entry's id and place; while it's
/// unfolded where its entries fold). A key changed to one another entry has is put back,
/// with a message. Gives true if it changed.
pub(crate) fn map<T: Entry>(
    ui: &mut egui::Ui,
    map: MapRow<T>,
    entries: &mut Vec<T>,
    mut key: impl FnMut(&mut egui::Ui, egui::Id, &mut T),
    mut value: impl FnMut(&mut egui::Ui, egui::Id, &mut T),
    mut children: impl FnMut(&mut egui::Ui, egui::Id, usize, &mut T),
) -> bool {
    let before = entries.clone();
    // The same map in Properties' pinned section has its own (`details_view`).
    let id = crate::details_view::scoped(ui.ctx(), array_field::array_id(map.id, map.of));
    // Folded or not for every object, as an array.
    let open_id = egui::Id::new(("details array open", map.id));
    let mut open = ui.data(|d| d.get_temp(open_id)).unwrap_or(true);
    // A grid shown for the first time is drawn greyed and unseen once, to be measured.
    let editable = map.enabled && (ui.is_enabled() || ui.is_sizing_pass());
    let enabled = map.enabled;
    let mut edits = Vec::new();

    // The map's row: ▾ Name | N entries  +  bin  ↺
    let indent = row_indent(ui.ctx());
    let name = cell(ui, true, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if indent > 0.0 {
            ui.add_space(indent);
        }
        let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        let colour = if entries.is_empty() { egui::Color32::TRANSPARENT } else { theme::TEXT_DIM };
        let arrow = egui::Button::new(egui::RichText::new(caret).size(11.0).color(colour)).frame(false);
        let arrow = ui.add_enabled(!entries.is_empty(), arrow);
        if arrow.on_hover_text(if open { "Fold" } else { "Unfold" }).clicked() {
            open = !open;
        }
        let label = ui.add_enabled(enabled, egui::Label::new(map.label));
        if !map.hint.is_empty() {
            label.on_hover_text(map.hint).on_disabled_hover_text(map.hint);
        }
    })
    .response;
    let cells = cell(ui, enabled, |ui| {
        let count = count_text(entries.len());
        let reset = if entries.as_slice() != map.default { RESET_WIDTH } else { 0.0 };
        let buttons = 2.0 * 18.0 + reset + 3.0 * ui.spacing().item_spacing.x;
        let room = ui.clip_rect().right() - ui.cursor().min.x - buttons;
        let font = egui::TextStyle::Body.resolve(ui.style());
        let shown = theme::fitted(ui, &count, font, theme::TEXT_DIM, room.max(24.0), 1);
        let cut = shown.text() != count;
        let label = ui.label(shown);
        if cut {
            label.on_hover_text(count);
        }
        if small_icon(ui, id.with("add"), icons::PLUS, "Add an entry under the default key", true).clicked() {
            edits.push(Edit::Add);
            open = true;
        }
        if small_icon(ui, id.with("empty"), icons::TRASH, "Remove all entries", !entries.is_empty()).clicked() {
            edits.push(Edit::Empty);
        }
        if entries.as_slice() != map.default {
            let arrow = egui::RichText::new(icons::ARROW_COUNTER_CLOCKWISE).size(12.0).color(theme::TEXT_DIM);
            if ui.add(egui::Button::new(arrow).frame(false)).on_hover_text("Reset to Default").clicked() {
                *entries = map.default.to_vec();
            }
        }
    })
    .response;
    ui.end_row();
    let rect = row_rect(ui, name.rect.union(cells.rect));
    let (whole, usual) = (Whole { items: entries.clone(), new: map.new.clone() }, Whole { items: map.default.to_vec(), new: map.new.clone() });
    if let Some(Whole { items, .. }) = property_menu::row_with_id(ui, id, map.label, rect, &whole, Some(&usual), editable, true) {
        *entries = items;
    }

    if open {
        for i in 0..entries.len() {
            let row = id.with(("element", i));
            let open_id = array_field::element_open_id(map.id, i);
            let mut unfolded = map.folds && ui.data(|d| d.get_temp(open_id)).unwrap_or(false);
            // The key, indented under the map's name, a fold arrow before it.
            let name = cell(ui, enabled, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.add_space(14.0 + indent);
                if map.folds {
                    let caret = if unfolded { icons::CARET_DOWN } else { icons::CARET_RIGHT };
                    let arrow = egui::Button::new(egui::RichText::new(caret).size(11.0).color(theme::TEXT_DIM)).frame(false);
                    if ui.add(arrow).on_hover_text(if unfolded { "Fold" } else { "Unfold" }).clicked() {
                        unfolded = !unfolded;
                        ui.data_mut(|d| d.insert_temp(open_id, unfolded));
                    }
                }
                ui.add_enabled_ui(editable, |ui| key(ui, row, &mut entries[i]));
            })
            .response;
            let cells = cell(ui, enabled, |ui| {
                // The value keeps to the panel, leaving room for its dropdown.
                let clip = ui.clip_rect();
                let menu = ELEMENT_MENU_WIDTH + ui.spacing().item_spacing.x;
                ui.set_clip_rect(clip.with_max_x((clip.right() - menu).max(ui.cursor().min.x)));
                value(ui, row, &mut entries[i]);
                ui.set_clip_rect(clip);
                let menu = ("Delete or duplicate this entry", ENTRY_MENU.as_slice());
                if let Some(edit) = array_field::element_menu(ui, row, (map.id, i), editable, menu) {
                    edits.push(edit);
                }
            })
            .response;
            ui.end_row();
            let rect = row_rect(ui, name.rect.union(cells.rect));
            // Its value pasted or reset, under its own key.
            let usual = entries[i].with_value_of(&map.new);
            // Named by its key (a text's without its quotes), for its menu's Copy Name.
            let shown = entries[i].key_text();
            let shown = shown.trim_matches('"');
            if let Some(new) = property_menu::row_with_id(ui, row, shown, rect, &entries[i], Some(&usual), editable, false) {
                entries[i] = entries[i].with_value_of(&new);
            }
            if !map.folds || unfolded {
                children(ui, row, i, &mut entries[i]);
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(open_id, open));
    // A key changed to one another entry has: put back.
    if entries.len() == before.len() {
        for i in 0..entries.len() {
            let used = (0..entries.len()).any(|j| j != i && entries[j].same_key(&entries[i]));
            if !entries[i].same_key(&before[i]) && used {
                property_menu::cannot(ui.ctx(), format!("Can't use the key {} in {}: another entry has it", entries[i].key_text(), map.label));
                entries[i] = before[i].with_value_of(&entries[i]);
            }
        }
    }
    for edit in edits {
        if let Err(why) = apply(entries, edit, &map.new, map.label) {
            property_menu::cannot(ui.ctx(), why);
        }
    }
    *entries != before
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    /// A map of names to numbers, as a test's.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Pair {
        key: String,
        value: f32,
    }

    fn pair(key: &str, value: f32) -> Pair {
        Pair { key: key.to_owned(), value }
    }

    impl Entry for Pair {
        fn same_key(&self, other: &Self) -> bool {
            self.key == other.key
        }
        fn key_text(&self) -> String {
            format!("{:?}", self.key)
        }
        fn next_key(&self) -> Option<Self> {
            Some(Pair { key: format!("{} 2", self.key), value: self.value })
        }
        fn with_value_of(&self, other: &Self) -> Self {
            Pair { key: self.key.clone(), value: other.value }
        }
    }

    /// + adds an entry under the default key, refused while one has it; Duplicate a copy
    /// under the next free key; Delete and the bin take them away.
    #[test]
    fn entries_are_added_duplicated_and_deleted_and_a_used_key_refused() {
        let new = pair("", 0.0);
        let mut entries = vec![pair("Lamp", 1.0)];
        assert_eq!(apply(&mut entries, Edit::Add, &new, "Moods"), Ok(true));
        assert_eq!(entries, [pair("Lamp", 1.0), pair("", 0.0)]);
        let refused = apply(&mut entries, Edit::Add, &new, "Moods");
        assert!(refused.as_ref().is_err_and(|why| why.contains("Moods") && why.contains("\"\"")), "{refused:?}");
        assert_eq!(entries.len(), 2, "not added");
        assert_eq!(apply(&mut entries, Edit::Duplicate(0), &new, "Moods"), Ok(true));
        assert_eq!(entries, [pair("Lamp", 1.0), pair("Lamp 2", 1.0), pair("", 0.0)]);
        assert_eq!(apply(&mut entries, Edit::Duplicate(0), &new, "Moods"), Ok(true), "past the taken one");
        assert_eq!(entries[1], pair("Lamp 2 2", 1.0));
        assert_eq!(apply(&mut entries, Edit::Delete(2), &new, "Moods"), Ok(true));
        assert_eq!(apply(&mut entries, Edit::Delete(9), &new, "Moods"), Ok(false));
        assert_eq!(apply(&mut entries, Edit::Empty, &new, "Moods"), Ok(true));
        assert!(entries.is_empty());
        assert_eq!((count_text(0), count_text(1), count_text(3)), ("0 entries".into(), "1 entry".into(), "3 entries".into()));
    }

    /// Draws a map of names to numbers in a grid as Properties does; gives its +, and
    /// each entry's key box.
    fn draw(ctx: &egui::Context, entries: &mut Vec<Pair>, events: Vec<egui::Event>) -> (egui::Pos2, Vec<egui::Pos2>, Option<String>) {
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 600.0))),
            ..Default::default()
        };
        let mut failed = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                property_menu::start_frame(ctx, || None);
                egui::Grid::new("moods").num_columns(2).show(ui, |ui| {
                    let row = MapRow { id: "moods", of: egui::Id::NULL, label: "Moods", hint: "", enabled: true, default: &[], new: pair("", 0.0), folds: false };
                    map(
                        ui,
                        row,
                        entries,
                        |ui, id, entry| array_field::text(ui, id, &mut entry.key, "", Some(80.0), str::to_owned),
                        |ui, _, entry| drop(ui.add(egui::DragValue::new(&mut entry.value))),
                        |_, _, _, _| {},
                    );
                });
                failed = property_menu::end_frame(ctx);
            });
        });
        let at = |id: egui::Id| ctx.read_response(id).map_or(egui::Pos2::ZERO, |r| r.rect.center());
        let id = array_field::array_id("moods", egui::Id::NULL);
        let boxes = (0..entries.len()).map(|i| at(id.with(("element", i)).with("text"))).collect();
        (at(id.with("add")), boxes, failed)
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    fn click(ctx: &egui::Context, entries: &mut Vec<Pair>, at: egui::Pos2) -> Option<String> {
        draw(ctx, entries, vec![egui::Event::PointerMoved(at), button(at, true)]);
        let failed = draw(ctx, entries, vec![button(at, false)]).2;
        draw(ctx, entries, vec![]);
        failed
    }

    fn enter() -> egui::Event {
        egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }
    }

    /// A key typed into an entry's key box counts on Enter, refused with a message where
    /// another entry has it; + is refused while an entry has the default key.
    #[test]
    fn a_typed_key_counts_unless_another_entry_has_it() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut entries = vec![pair("Calm", 1.0), pair("Dark", 0.0)];
        draw(&ctx, &mut entries, vec![]);
        let (add, boxes, _) = draw(&ctx, &mut entries, vec![]);
        // Its text chosen whole, then typed over.
        let typed = |entries: &mut Vec<Pair>, at: egui::Pos2, text: &str| {
            click(&ctx, entries, at);
            let all = egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
            draw(&ctx, entries, vec![all]);
            draw(&ctx, entries, vec![egui::Event::Text(text.into())]);
            let failed = draw(&ctx, entries, vec![enter()]).2;
            draw(&ctx, entries, vec![]);
            failed
        };
        assert_eq!(typed(&mut entries, boxes[1], "Dark Out"), None);
        assert_eq!(entries, [pair("Calm", 1.0), pair("Dark Out", 0.0)]);
        let failed = typed(&mut entries, boxes[1], "Calm");
        assert!(failed.as_ref().is_some_and(|why| why.contains("\"Calm\"") && why.contains("Moods")), "{failed:?}");
        assert_eq!(entries, [pair("Calm", 1.0), pair("Dark Out", 0.0)], "put back");

        assert_eq!(click(&ctx, &mut entries, add), None);
        assert_eq!(entries.last(), Some(&pair("", 0.0)));
        let failed = click(&ctx, &mut entries, add);
        assert!(failed.is_some() && entries.len() == 3, "{failed:?}");
    }
}
