//! Properties' sections for the game's own components (roadmap item 49 part a3): plain
//! Bevy components a game registers with `register_game_component`, kept in a level
//! object's `game_components` as their text. Each one the object has is a section named
//! for it, its fields read by Bevy's reflection and shown as the rows of a class's
//! fields: numbers, check boxes, texts and lists with the very rows class fields have
//! (`class_field_row`), enums as a dropdown of their variants, `Vec2` / `Vec3` as boxes
//! and colours as a swatch, each with its reset arrow and right-click menu (Copy,
//! Paste, Reset to Default), pinned per component and shown by Show Only Changed. What
//! changes is written back as the level writes it, so it's undone, saved and copied to
//! the others selected as the rest of the object. A list of structs is an array as a
//! class's: its items `[0]`, `[1]`... each folded with its fields' rows under it; a list
//! of vectors, rotations, colours, enums or `Option`s too, each item whole on its row
//! (an `Option` a tick, its value's row under it). A map is a row per entry as Unreal's
//! `TMap`: its key in the name column, its value beside it (`map_field`). The
//! section's menu has Remove Component; + Add in the Components list offers the game's
//! components. As Unreal's Details shows an actor component's `UPROPERTY`s.

use std::{
    any::TypeId,
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

use bevy::{
    prelude::*,
    reflect::{
        serde::{TypedReflectDeserializer, TypedReflectSerializer},
        attributes::CustomAttributes, DynamicEnum, DynamicStruct, DynamicTuple, DynamicVariant, NamedField, ReflectFromReflect, ReflectMut, ReflectRef, TypeInfo, TypeRegistration,
        TypeRegistry, UnnamedField, VariantInfo,
    },
};
use bevy_egui::egui;
use nos_engine::{
    actor::{FieldInfo, FieldKind, FieldList},
    game_state::{apply_whole, default_game_component, field_info, missing_object, missing_object_name, read_game_component, write_game_component, DataOf, OnlyWith},
    level::LevelObjectData,
};
use ron::{Number, Value};
use serde::de::{DeserializeSeed, SeqAccess, Visitor};

use super::{class_field_row, field_row, greyed_unless, indented, indented_by, note, row_indent, unit_of, xyz, ClassLabel, Files, Panel};
use crate::{
    array_field::{self, Array, Element},
    colour_picker, details_view,
    map_field::{self, Entry, MapRow},
    number_field,
    object_picker::Candidate,
    property_menu::{self, RowValue},
    theme::{self, icons},
};

impl Panel<'_, '_> {
    /// A section for each of the game's components the object has, by its name; `of`
    /// tells its rows apart from another's (the object's entity, or it and a component's
    /// name for one of its components shown as an object).
    pub(super) fn game_components(&mut self, object: &mut LevelObjectData, of: impl std::hash::Hash, commands: &mut Commands) {
        let names: Vec<String> = object.game_components.keys().cloned().collect();
        let removable = !self.files.playing;
        let whose = egui::Id::new(of);
        for name in names {
            let words = search_words(&name, &object.game_components[&name]);
            let of = whose.with(("game component", name.as_str()));
            let texts = &mut object.game_components;
            let removed = self.section_with(&name, &words, Some(removable), |ui, files| {
                if let Some(text) = texts.get_mut(&name) {
                    component_rows(ui, &name, text, of, files, commands);
                }
            });
            if removed && removable {
                object.game_components.remove(&name);
            }
        }
    }
}

/// What a game component's section is found by besides its name: its fields' names as
/// shown and as in the code (also those of a struct or enum variant inside it),
/// lowercase.
fn search_words(name: &str, text: &str) -> String {
    let Ok(value) = read_game_component(name, text) else { return String::new() };
    if !matches!(value.reflect_ref(), ReflectRef::Struct(_)) {
        return String::new();
    }
    let mut words = Vec::new();
    field_words(value.as_partial_reflect(), &mut words, 0);
    words.join("\n").to_lowercase()
}

fn field_words(value: &dyn PartialReflect, words: &mut Vec<String>, depth: usize) {
    let (list, keys) = field_list(value, value, &Said::default(), Names(&[]));
    for (i, (key, _)) in keys.iter().enumerate() {
        words.push(list.display_name(key));
        // A tuple variant's fields are found by "Value", not their place's number.
        if field_name(value, i).is_some() {
            words.push(key.clone());
        }
        if let Some(field) = field_at(value, i).filter(|field| has_rows_inside(*field) && depth < MOST_DEPTH) {
            field_words(field, words, depth + 1);
        }
        // A list of structs' items' fields, or of enums' variants' fields (a map's
        // values' too), also while it has none.
        let items = match field_at(value, i).and_then(PartialReflect::get_represented_type_info) {
            Some(TypeInfo::List(list)) => list.item_info(),
            Some(TypeInfo::Map(map)) => map.value_info(),
            _ => None,
        };
        if let Some(item) = items {
            let mut named = |field: &NamedField| {
                words.push(field.name().to_owned());
                words.extend(Some(field_info(field.custom_attributes(), field.docs()).display_name).filter(|shown| !shown.is_empty()));
            };
            match Some(item) {
                Some(TypeInfo::Struct(item)) if !shown_whole().contains(&item.type_id()) => item.iter().for_each(&mut named),
                Some(TypeInfo::Enum(item)) if !shown_whole().contains(&item.type_id()) => {
                    for variant in item.iter() {
                        if let VariantInfo::Struct(fields) = variant {
                            fields.iter().for_each(&mut named);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// How deep rows go inside rows (a struct in a struct...).
const MOST_DEPTH: usize = 8;

/// The rows of the game component `name`, from its `text` (written back where a row
/// changes it); a note for one this program doesn't have or can't read, kept as it is.
fn component_rows(ui: &mut egui::Ui, name: &str, text: &mut String, of: egui::Id, files: &Files, commands: &mut Commands) {
    // Its pinned rows are the component's, wherever it is.
    let group = details_view::game_component_group(name);
    details_view::set_group(ui.ctx(), &group);
    let Some(default) = default_game_component(name) else {
        note(ui, "This program doesn't have this component: it's kept as the level has it. Open the level in the game's own editor.");
        return;
    };
    let mut value = match read_game_component(name, text) {
        Ok(value) => value,
        Err(why) => {
            note(ui, &format!("It can't be read ({why}): it's kept as the level has it."));
            return;
        }
    };
    if files.playing {
        note(ui, "Its values now, while playing. Stop puts back what they were as play began.");
    }
    let ReflectRef::Struct(fields) = value.reflect_ref() else {
        note(ui, "Its values are set in code: only a component with named fields shows them here.");
        return;
    };
    if fields.field_len() == 0 {
        note(ui, "It has no settings.");
        return;
    }
    let types = files.game_types.read();
    let place = Place { of, files, types: &types, group, depth: 0, carried: Said::default() };
    let mut changed = false;
    egui::Grid::new(of.with("rows")).num_columns(3).show(ui, |ui| {
        changed = place.rows(ui, value.as_partial_reflect_mut(), default.as_partial_reflect(), commands);
    });
    drop(types);
    if changed {
        match write_game_component(value.as_partial_reflect()) {
            Ok(written) => *text = written,
            Err(why) => warn!("{name} can't be written: {why}"),
        }
    }
}

/// Where rows are drawn: a game component's own, or those of a struct or enum variant
/// inside it.
struct Place<'a, 'w> {
    /// The object, component and field shown, for the rows' widgets' ids.
    of: egui::Id,
    files: &'a Files<'w>,
    types: &'a TypeRegistry,
    /// What its rows are pinned under (`details_view::set_group`).
    group: String,
    /// How many rows it's inside.
    depth: usize,
    /// What a field says that the rows of its `Option`'s value or enum variant's fields
    /// say too: its asset or data kind (and an `Option`'s unit and limits); nothing for
    /// other rows.
    carried: Said,
}

impl Place<'_, '_> {
    /// The level's objects, for `Entity` fields.
    fn names(&self) -> Names<'_> {
        Names(&self.files.objects)
    }

    /// The rows of the fields of `value` (a struct, or an enum's variant), `default`
    /// being the same type's default (of the same variant); gives true if one changed.
    fn rows(&self, ui: &mut egui::Ui, value: &mut dyn PartialReflect, default: &dyn PartialReflect, commands: &mut Commands) -> bool {
        let names = self.names();
        let (list, keys) = field_list(value, default, &self.carried, names);
        // The values class fields' rows are drawn over, also for edit conditions:
        // those that differ from the default.
        let mut values = BTreeMap::new();
        for (i, (key, _)) in keys.iter().enumerate() {
            let Some((_, usual)) = list.defaults.iter().find(|(field, _)| field == key) else { continue };
            if let Some((now, _)) = field_at(value, i).and_then(|field| simple_value(field, names)) {
                if now != *usual {
                    values.insert(key.clone(), now);
                }
            }
        }
        let mut changed = false;
        for (i, (key, said)) in keys.iter().enumerate() {
            let (Some(field), Some(usual)) = (field_at_mut(value, i), field_at(default, i)) else { continue };
            changed |= self.row(ui, &list, (key, said), &mut values, field, usual, commands);
        }
        changed
    }

    /// Draws the row of the field `key` of `list` (`default` its default value, `said`
    /// what its code says) and those inside it, and gives true if it changed it.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        ui: &mut egui::Ui,
        list: &FieldList,
        (key, said): (&str, &Said),
        values: &mut BTreeMap<String, Value>,
        field: &mut dyn PartialReflect,
        default: &dyn PartialReflect,
        commands: &mut Commands,
    ) -> bool {
        // Numbers, check boxes, texts, objects and lists of them: class fields' own rows.
        if let Some((_, usual)) = list.defaults.iter().find(|(field, _)| field == key) {
            let Some((now, _)) = simple_value(field, self.names()) else { return false };
            let key = key.to_owned();
            class_field_row(ui, list, (&key, usual), values, self.of, self.files, commands);
            let new = values.get(&key).cloned().unwrap_or_else(|| usual.clone());
            return new != now && set_simple(field, &new, self.names());
        }
        let info = list.info(key);
        let enabled = list.editable(key, values);
        if !enabled && info.edit_condition_hides {
            return false;
        }
        let label = list.display_name(key);
        let name_cell = |ui: &mut egui::Ui| drop(ClassLabel { of: self.of, name: key, text: &label, info, enabled }.show(ui));
        let hint = info.tooltip.as_str();
        let (unit, limits) = (unit_of(info), info.range());
        let range = *limits.start() as f32..=*limits.end() as f32;
        // Before enums: a `Color` is one.
        if let (Some(now), Some(usual)) = (vector_of(field), vector_of(default)) {
            return match (now, usual) {
                (Vector::Three(now), Vector::Three(usual)) => {
                    let mut new = now;
                    field_row(ui, &label, hint, name_cell, &mut new, Some(&usual), |ui, v| greyed_unless(ui, enabled, |ui| xyz(ui, v, 0.05, range, unit)));
                    new != now && field.try_apply(&Vec3::from_array(new)).is_ok()
                }
                (Vector::Two(now), Vector::Two(usual)) => {
                    let mut new = now;
                    field_row(ui, &label, hint, name_cell, &mut new, Some(&usual), |ui, v| greyed_unless(ui, enabled, |ui| xyz(ui, v, 0.05, range, unit)));
                    new != now && field.try_apply(&Vec2::from_array(new)).is_ok()
                }
                _ => false,
            };
        }
        // Before structs: a `Quat` is one. In degrees, as an object's Rotation.
        if let (Some(now), Some(usual)) = (field.try_downcast_ref::<Quat>().map(degrees), default.try_downcast_ref::<Quat>().map(degrees)) {
            let mut new = now;
            let any = f32::NEG_INFINITY..=f32::INFINITY;
            field_row(ui, &label, hint, name_cell, &mut new, Some(&usual), |ui, v| greyed_unless(ui, enabled, |ui| xyz(ui, v, 0.5, any, "°")));
            let [x, y, z] = new.map(f32::to_radians);
            return new != now && field.try_apply(&Quat::from_euler(EulerRot::YXZ, y, x, z)).is_ok();
        }
        if let (Some(now), Some(usual)) = (colour_of(field), colour_of(default)) {
            let mut new = now;
            let id = format!("{:?} {}", self.of, key);
            field_row(ui, &label, hint, name_cell, &mut new, Some(&usual), |ui, v| greyed_unless(ui, enabled, |ui| drop(colour_picker::swatch(ui, &id, v, true))));
            return new != now && set_colour(field, new);
        }
        // An `Option`: a tick, and its value under it while it's ticked.
        if is_option(field) {
            let (was, usual) = (variant_of(field).as_deref() == Some("Some"), variant_of(default).as_deref() == Some("Some"));
            let mut now = was;
            field_row(ui, &label, hint, name_cell, &mut now, Some(&usual), |ui, on| greyed_unless(ui, enabled, |ui| drop(ui.checkbox(on, ""))));
            let changed = now != was && self.choose_variant(ui, field, default, if now { "Some" } else { "None" }, &label);
            // A `#[reflect(@AssetKind::Sound)]` on an `Option<String>` makes its value a picker.
            let info = FieldInfo { units: info.units, clamp_min: info.clamp_min, clamp_max: info.clamp_max, asset: info.asset, ..FieldInfo::NONE };
            let carried = Said { info, data: said.data, only_with: None };
            return self.variant_rows(ui, key, enabled, field, default, carried, commands) | changed;
        }
        // An enum: a dropdown of its variants, the chosen one's fields under it.
        if let (Some(variants), Some(was), Some(usual)) = (variants_of(field), variant_of(field), variant_of(default)) {
            let mut chosen = was.clone();
            let id = self.of.with(key);
            field_row(ui, &label, hint, name_cell, &mut chosen, Some(&usual), |ui, chosen| {
                greyed_unless(ui, enabled, |ui| {
                    egui::ComboBox::from_id_salt(id).selected_text(chosen.as_str()).show_ui(ui, |ui| {
                        for variant in variants {
                            ui.selectable_value(chosen, (*variant).to_owned(), *variant);
                        }
                    });
                });
            });
            let changed = chosen != was && self.choose_variant(ui, field, default, &chosen, &label);
            // Its asset kind is its variants' texts', as Where It's Used finds them
            // (`for_each_asset_path`).
            let info = FieldInfo { asset: info.asset, ..FieldInfo::NONE };
            let carried = Said { info, data: said.data, only_with: None };
            return self.variant_rows(ui, key, enabled, field, default, carried, commands) | changed;
        }
        // A struct: folded, as Unreal's, its fields under it once unfolded.
        if matches!(field.reflect_ref(), ReflectRef::Struct(_)) && self.depth < MOST_DEPTH {
            return self.struct_row(ui, key, &label, info, enabled, field, default, commands);
        }
        // A list: an array as a class's, its items folded structs, or each shown whole on
        // its row (a vector, a rotation, a colour, an enum).
        if let Some((items, new)) = list_items(field, self.types).filter(|_| self.depth < MOST_DEPTH) {
            let changed = match items {
                ItemRows::Folded => self.struct_list_row(ui, key, &label, info, enabled, field, default, new, commands),
                ItemRows::Whole => self.whole_list_row(ui, key, &label, (info, said), enabled, field, default, new, commands),
                ItemRows::Simple => None,
            };
            if let Some(changed) = changed {
                return changed;
            }
        }
        // A map: a row per entry, its key and its value, as Unreal's `TMap`.
        if self.depth < MOST_DEPTH {
            if let Some(changed) = self.map_row(ui, key, &label, (info, said), enabled, field, default, commands) {
                return changed;
            }
        }
        // Not one of those (a set, a fixed-size array, a list of lists, a map whose keys
        // or values have no rows): as a class's.
        let modified = field.reflect_partial_eq(default) != Some(true);
        if details_view::shows_row(ui, &label, modified) {
            name_cell(ui);
            ui.weak("set in code");
            ui.end_row();
        }
        false
    }

    /// A struct's own row (its name, a fold arrow, a reset arrow where it isn't its
    /// default) and, unfolded, its fields' rows under it.
    #[allow(clippy::too_many_arguments)]
    fn struct_row(
        &self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        info: &FieldInfo,
        enabled: bool,
        field: &mut dyn PartialReflect,
        default: &dyn PartialReflect,
        commands: &mut Commands,
    ) -> bool {
        let modified = field.reflect_partial_eq(default) != Some(true);
        // Folded or not for every object, as an array.
        let open_id = egui::Id::new(("game component struct open", &self.group, key));
        let mut open = ui.data(|d| d.get_temp(open_id)).unwrap_or(false);
        let mut changed = false;
        if details_view::shows_row(ui, label, modified) {
            let indent = row_indent(ui.ctx());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.add_space(indent);
                let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
                let arrow = egui::Button::new(egui::RichText::new(caret).size(11.0).color(theme::TEXT_DIM)).frame(false);
                if ui.add(arrow).on_hover_text(if open { "Fold" } else { "Unfold" }).clicked() {
                    open = !open;
                }
                let name = ui.add_enabled(enabled, egui::Label::new(label));
                if !info.tooltip.is_empty() {
                    name.on_hover_text(&info.tooltip).on_disabled_hover_text(&info.tooltip);
                }
            });
            ui.label("");
            if enabled && modified && ui.small_button(icons::ARROW_COUNTER_CLOCKWISE).on_hover_text("Reset to Default").clicked() {
                changed = apply_whole(field, default).is_ok();
            }
            ui.end_row();
            ui.data_mut(|d| d.insert_temp(open_id, open));
        }
        // Where only some rows show (only changed ones, the pinned), without the fold.
        if enabled && (open || details_view::picks_rows(ui)) {
            changed |= self.inside(ui, key, field, default, Said::default(), commands);
        }
        changed
    }

    /// A list of structs' own row, as a class array's (how many, + to add one, the bin
    /// to empty it, a reset arrow), and while it's open each item's: `[0]`, `[1]`... with
    /// its dropdown (Insert, Delete, Duplicate) and drag handle, folded, its fields' rows
    /// under it once unfolded; `new` what an item added is. Gives whether it changed,
    /// none where an item can't be made of its own type (shown as set in code).
    #[allow(clippy::too_many_arguments)]
    fn struct_list_row(
        &self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        info: &FieldInfo,
        enabled: bool,
        field: &mut dyn PartialReflect,
        default: &dyn PartialReflect,
        new: Box<dyn Reflect>,
        commands: &mut Commands,
    ) -> Option<bool> {
        let (mut items, defaults) = (ListItem::all(field, self.types)?, ListItem::all(default, self.types)?);
        if !details_view::shows_row(ui, label, items != defaults) {
            return Some(false);
        }
        let new = ListItem { value: new.into_partial_reflect(), types: self.types };
        let id = format!("class.{key}");
        let array = Array { id: &id, of: self.of, label, hint: &info.tooltip, enabled, default: &defaults, new: new.clone(), within: None };
        let changed = array_field::array_of_folded(
            ui,
            array,
            &mut items,
            |ui, _, item| drop(ui.weak(fields_text(field_count(item.value.as_ref())))),
            |ui, row, i, item| {
                // Greyed out: not changed, as a struct's.
                if !enabled {
                    return;
                }
                let inner = Place { of: row, files: self.files, types: self.types, group: format!("{} > {key} > [{i}]", self.group), depth: self.depth + 1, carried: Said::default() };
                let was = property_menu::set_item(ui.ctx(), Some(row));
                details_view::set_group(ui.ctx(), &inner.group);
                // Under the item's name, past its handle and fold arrow.
                indented_by(ui, array_field::FOLDED_ELEMENT_INDENT, |ui| inner.rows(ui, item.value.as_mut(), new.value.as_ref(), commands));
                details_view::set_group(ui.ctx(), &self.group);
                property_menu::set_item(ui.ctx(), was);
            },
        );
        Some(changed && ListItem::set_all(field, items))
    }

    /// A list of vectors, rotations, colours, enums or `Option`s: its own row as a class
    /// array's (how many, +, the bin, a reset arrow), and while it's open each item's,
    /// `[0]`, `[1]`... with its dropdown (Insert, Delete, Duplicate) and drag handle, the
    /// item whole on it: X, Y and Z boxes (a rotation's in degrees), a colour's swatch, an
    /// enum's dropdown of its variants, the chosen one's fields' rows under it, an
    /// `Option`'s tick, its value's row under it while it's ticked. The field's unit and
    /// limits are each item's (an `Option`'s value's), its asset or data kind its variants'
    /// texts'. `new` is what an item added is. Gives whether it changed, none where an item
    /// can't be had of its own type (shown as set in code).
    #[allow(clippy::too_many_arguments)]
    fn whole_list_row(
        &self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        (info, said): (&FieldInfo, &Said),
        enabled: bool,
        field: &mut dyn PartialReflect,
        default: &dyn PartialReflect,
        new: Box<dyn Reflect>,
        commands: &mut Commands,
    ) -> Option<bool> {
        let (mut items, defaults) = (ListItem::all(field, self.types)?, ListItem::all(default, self.types)?);
        if !details_view::shows_row(ui, label, items != defaults) {
            return Some(false);
        }
        let new = ListItem { value: new.into_partial_reflect(), types: self.types };
        let id = format!("class.{key}");
        let array = Array { id: &id, of: self.of, label, hint: &info.tooltip, enabled, default: &defaults, new: new.clone(), within: None };
        let limits = info.range();
        let numbers = (unit_of(info), *limits.start() as f32..=*limits.end() as f32);
        let carried = carried_into_items(info, said, new.value.as_ref());
        let mut index = 0;
        let changed = array_field::array_with_children(
            ui,
            array,
            &mut items,
            // As narrow as the other fields' are: their reset arrows stay on the panel.
            |ui, row, item| {
                super::beside_resets(ui, |ui| {
                    self.whole_item(ui, row, item, &new, numbers.clone(), label);
                    false
                })
            },
            |ui, row, item| {
                let i = index;
                index += 1;
                // Greyed out: not changed, as a struct's.
                if enabled {
                    self.whole_item_rows(ui, (row, format!("{} > {key} > [{i}]", self.group)), item, &new, carried.clone(), commands);
                }
            },
        );
        Some(changed && ListItem::set_all(field, items))
    }

    /// The rows under an item shown whole on its row ([`Self::whole_item`]): an enum's
    /// variant's fields, an `Option`'s value while it's ticked (none for a colour, which is
    /// an enum); under its name, past an array's handle, as Properties' own arrays' rows
    /// are, pinned under `group`, its own (copied with it, `property_menu::set_item`).
    fn whole_item_rows(&self, ui: &mut egui::Ui, (row, group): (egui::Id, String), item: &mut ListItem, new: &ListItem, carried: Said, commands: &mut Commands) {
        let rows = field_count(item.value.as_ref()) > 0 && row_numbers(item.value.as_ref()).is_none();
        let Some(variant) = variant_of(item.value.as_ref()).filter(|_| rows) else { return };
        let made;
        let usual = if variant_of(new.value.as_ref()).as_deref() == Some(variant.as_str()) {
            new.value.as_ref()
        } else {
            made = variant_default(item.value.as_ref(), &variant, self.types);
            made.as_ref()
        };
        let inner = Place { of: row, files: self.files, types: self.types, group, depth: self.depth + 1, carried };
        let was = property_menu::set_item(ui.ctx(), Some(row));
        details_view::set_group(ui.ctx(), &inner.group);
        indented_by(ui, super::SETTING_INDENT, |ui| inner.rows(ui, item.value.as_mut(), usual, commands));
        details_view::set_group(ui.ctx(), &self.group);
        property_menu::set_item(ui.ctx(), was);
    }

    /// A map: its own row as Unreal's `TMap`'s (how many entries, +, the bin, a reset
    /// arrow), and while it's open each entry's (`map_field`): its key in the name column
    /// (a text box, a whole number, a tick, an enum's dropdown), its value beside it as a
    /// list's item is (a number with the field's unit and limits, a tick, a text, an
    /// asset, data or object picker; a vector, rotation, colour, enum or `Option` whole,
    /// its fields' rows under it; a struct folded, its fields' rows under it once
    /// unfolded) and its dropdown (Delete, Duplicate). An entry added is under its key
    /// type's default, with its value type's default. Gives whether it changed; none for
    /// a map whose keys or values have no rows, or one not had of its own types (shown as
    /// set in code).
    #[allow(clippy::too_many_arguments)]
    fn map_row(
        &self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        (info, said): (&FieldInfo, &Said),
        enabled: bool,
        field: &mut dyn PartialReflect,
        default: &dyn PartialReflect,
        commands: &mut Commands,
    ) -> Option<bool> {
        let Some(TypeInfo::Map(map)) = field.get_represented_type_info() else { return None };
        let (key_info, value_info) = (map.key_info()?, map.value_info()?);
        let values = value_rows(value_info).filter(|_| key_shown(key_info))?;
        let types = self.types;
        let new = MapEntry {
            key: ListItem { value: new_item(key_info, types)?.into_partial_reflect(), types },
            value: ListItem { value: new_item(value_info, types)?.into_partial_reflect(), types },
            map: map.type_id(),
        };
        let (mut entries, defaults) = (MapEntry::all(field, types)?, MapEntry::all(default, types)?);
        if !details_view::shows_row(ui, label, entries != defaults) {
            return Some(false);
        }
        let id = format!("class.{key}");
        let row = MapRow { id: &id, of: self.of, label, hint: &info.tooltip, enabled, default: &defaults, new: new.clone(), folds: values == ItemRows::Folded };
        let limits = info.range();
        let numbers = (unit_of(info), *limits.start() as f32..=*limits.end() as f32);
        let carried = carried_into_items(info, said, new.value.value.as_ref());
        // Both an entry's value and the rows under it may open a picker.
        let commands = RefCell::new(commands);
        let changed = map_field::map(
            ui,
            row,
            &mut entries,
            |ui, row, entry| self.key_cell(ui, row, &mut entry.key),
            |ui, row, entry| match values {
                ItemRows::Simple => self.simple_item(ui, (row, &id), entry.value.value.as_mut(), said, &mut commands.borrow_mut()),
                ItemRows::Whole => super::beside_resets(ui, |ui| {
                    self.whole_item(ui, row, &mut entry.value, &new.value, numbers.clone(), label);
                    false
                }),
                ItemRows::Folded => drop(ui.weak(fields_text(field_count(entry.value.value.as_ref())))),
            },
            |ui, row, _, entry| {
                // Greyed out: not changed, as a struct's.
                if !enabled {
                    return;
                }
                let group = format!("{} > {key} > {}", self.group, entry.key.clipboard_text());
                match values {
                    ItemRows::Simple => {}
                    ItemRows::Whole => self.whole_item_rows(ui, (row, group), &mut entry.value, &new.value, carried.clone(), &mut commands.borrow_mut()),
                    ItemRows::Folded => {
                        let inner = Place { of: row, files: self.files, types, group, depth: self.depth + 1, carried: Said::default() };
                        let was = property_menu::set_item(ui.ctx(), Some(row));
                        details_view::set_group(ui.ctx(), &inner.group);
                        indented_by(ui, super::SETTING_INDENT, |ui| inner.rows(ui, entry.value.value.as_mut(), new.value.value.as_ref(), &mut commands.borrow_mut()));
                        details_view::set_group(ui.ctx(), &self.group);
                        property_menu::set_item(ui.ctx(), was);
                    }
                }
            },
        );
        Some(changed && MapEntry::set_all(field, entries))
    }

    /// A map entry's key in the name column, changed in place: a text box (what's typed
    /// counts on Enter, or when it's left), a whole number (counted once it's let go of),
    /// a tick, an enum's dropdown of its variants.
    fn key_cell(&self, ui: &mut egui::Ui, row: egui::Id, key: &mut ListItem) {
        let key = key.value.as_mut();
        if let Some(text) = key.try_downcast_mut::<String>() {
            // As wide also where the column was narrower: a grid's cell is held to its
            // column's last width.
            ui.scope(|ui| {
                ui.set_width(KEY_WIDTH);
                array_field::text(ui, row, text, "", Some(KEY_WIDTH), str::to_owned);
            });
            return;
        }
        if let Some(on) = key.try_downcast_mut::<bool>() {
            ui.checkbox(on, "");
            return;
        }
        if let (Some(variants), Some(was)) = (variants_of(key), variant_of(key)) {
            let mut chosen = was.clone();
            egui::ComboBox::from_id_salt(row.with("key")).width(KEY_WIDTH).selected_text(chosen.as_str()).show_ui(ui, |ui| {
                for variant in variants {
                    ui.selectable_value(&mut chosen, (*variant).to_owned(), *variant);
                }
            });
            if chosen != was {
                set_variant(key, &chosen, self.types);
            }
            return;
        }
        let Some(Value::Number(now)) = scalar_value(key, self.names()) else { return };
        // While it's dragged or typed into, what it'll be: one key, not each it passes.
        let pending = row.with("key number");
        let mut n = ui.data(|d| d.get_temp::<i64>(pending)).unwrap_or_else(|| now.into_f64().round() as i64);
        let field = ui.add(egui::DragValue::new(&mut n).speed(0.1));
        if field.dragged() || field.has_focus() {
            ui.data_mut(|d| d.insert_temp(pending, n));
        } else {
            ui.data_mut(|d| d.remove::<i64>(pending));
            if Value::Number(Number::Integer(n)) != Value::Number(now) {
                set_simple(key, &Value::Number(Number::Integer(n)), self.names());
            }
        }
    }

    /// A map entry's value that's a number, a bool, a text or an object, changed in place
    /// as a class array's element is: a number box with the field's unit and limits (a
    /// whole number's), a tick, a text box, an asset or data picker of the field's kind,
    /// an object picker (only objects with the component it says); `id` its row's and its
    /// map's, for its picker.
    fn simple_item(&self, ui: &mut egui::Ui, (row, map): (egui::Id, &str), value: &mut dyn PartialReflect, said: &Said, commands: &mut Commands) {
        let names = self.names();
        let Some(was) = scalar_value(value, names) else { return };
        let mut now = was.clone();
        let picker = format!("{map} {row:?}");
        let info = &said.info;
        match &mut now {
            Value::Bool(on) => drop(ui.checkbox(on, "")),
            Value::String(name) if names_an_object(value) => {
                let class = said.only_with.map(super::with_component).unwrap_or_default();
                let mut chosen = (!name.is_empty()).then(|| name.clone());
                super::beside_resets(ui, |ui| self.files.class_object_picker(ui, &picker, &mut chosen, &class, commands));
                *name = chosen.unwrap_or_default();
            }
            Value::String(path) if said.data.is_some() => {
                let kind = said.data.unwrap_or_default();
                super::beside_resets(ui, |ui| self.files.class_data_picker(ui, &picker, path, kind, commands));
            }
            Value::String(text) => match info.asset {
                Some(kind) => super::beside_resets(ui, |ui| self.files.class_asset_picker(ui, &picker, text, kind, commands)),
                // Not the key's box (`key_cell`), on the same row.
                None => array_field::text(ui, row.with("value"), text, "", Some(super::CLASS_TEXT_WIDTH), str::to_owned),
            },
            Value::Number(number) => {
                let whole = matches!(was, Value::Number(Number::Integer(_)));
                let mut n = number.into_f64();
                let range = info.range();
                let field = number_field::number(ui, &mut n, if whole { 1.0 } else { 0.05 }, range, unit_of(info)).clamp_existing_to_range(false);
                ui.add(if whole { field.fixed_decimals(0) } else { field });
                *number = if whole { Number::Integer(n.round() as i64) } else { Number::new(n) };
            }
            _ => {}
        }
        if now != was {
            set_simple(value, &now, names);
        }
    }

    /// Draws an item of a list shown whole on its row ([`Self::whole_list_row`], or a
    /// map's value) and changes it in place: a rotation's X, Y and Z in degrees, a
    /// vector's in `unit` within `range`, a colour's swatch, an `Option`'s tick, an enum's
    /// dropdown (a variant chosen as `new` has it where it's the same one, else with its
    /// fields' types' defaults; a toast where it can't be made).
    fn whole_item(&self, ui: &mut egui::Ui, row: egui::Id, item: &mut ListItem, new: &ListItem, (unit, range): (&'static str, std::ops::RangeInclusive<f32>), label: &str) {
        let value = item.value.as_mut();
        if let Some(was) = row_numbers(value) {
            let mut now = was.clone();
            if value.try_downcast_ref::<Quat>().is_some() {
                xyz(ui, &mut now, 0.5, f32::NEG_INFINITY..=f32::INFINITY, "°");
            } else if vector_of(value).is_some() {
                xyz(ui, &mut now, 0.05, range, unit);
            } else {
                drop(colour_picker::swatch(ui, &format!("{row:?}"), &mut now, true));
            }
            if now != was {
                set_row_numbers(value, &now);
            }
            return;
        }
        // An `Option`: its tick, its value's row under it.
        if is_option(value) {
            let was = variant_of(value).as_deref() == Some("Some");
            let mut on = was;
            ui.checkbox(&mut on, "");
            let variant = if on { "Some" } else { "None" };
            if on != was && !set_variant(value, variant, self.types) {
                property_menu::cannot_paste(ui.ctx(), label, variant);
            }
            return;
        }
        let (Some(variants), Some(was)) = (variants_of(value), variant_of(value)) else { return };
        let mut chosen = was.clone();
        egui::ComboBox::from_id_salt(row.with("variant")).selected_text(chosen.as_str()).show_ui(ui, |ui| {
            for variant in variants {
                ui.selectable_value(&mut chosen, (*variant).to_owned(), *variant);
            }
        });
        if chosen != was {
            let set = if variant_of(new.value.as_ref()).as_deref() == Some(chosen.as_str()) {
                apply_whole(value, new.value.as_ref()).is_ok()
            } else {
                set_variant(value, &chosen, self.types)
            };
            if !set {
                property_menu::cannot_paste(ui.ctx(), label, &chosen);
            }
        }
    }

    /// The rows of the fields of the enum `field`'s variant, under its row; their
    /// defaults the default's where it's the same variant, else their types'; `carried`
    /// what the field says that they say too.
    #[allow(clippy::too_many_arguments)]
    fn variant_rows(
        &self,
        ui: &mut egui::Ui,
        key: &str,
        enabled: bool,
        field: &mut dyn PartialReflect,
        default: &dyn PartialReflect,
        carried: Said,
        commands: &mut Commands,
    ) -> bool {
        let Some(variant) = variant_of(field) else { return false };
        if !enabled || field_count(field) == 0 || self.depth >= MOST_DEPTH {
            return false;
        }
        let made;
        let usual = if variant_of(default).as_deref() == Some(variant.as_str()) {
            default
        } else {
            made = variant_default(field, &variant, self.types);
            made.as_ref()
        };
        self.inside(ui, key, field, usual, carried, commands)
    }

    /// The rows inside the field `key`, indented under its row and pinned apart.
    fn inside(&self, ui: &mut egui::Ui, key: &str, field: &mut dyn PartialReflect, default: &dyn PartialReflect, carried: Said, commands: &mut Commands) -> bool {
        let group = format!("{} > {key}", self.group);
        let inner = Place { of: self.of.with(key), files: self.files, types: self.types, group, depth: self.depth + 1, carried };
        details_view::set_group(ui.ctx(), &inner.group);
        let changed = indented(ui, |ui| inner.rows(ui, field, default, commands));
        details_view::set_group(ui.ctx(), &self.group);
        changed
    }

    /// Makes the enum `field` the variant `name`: as its default is where that's the
    /// same variant, else with its fields' types' defaults; a toast where it can't be.
    fn choose_variant(&self, ui: &egui::Ui, field: &mut dyn PartialReflect, default: &dyn PartialReflect, name: &str, label: &str) -> bool {
        let set = if variant_of(default).as_deref() == Some(name) { apply_whole(field, default).is_ok() } else { set_variant(field, name, self.types) };
        if !set {
            property_menu::cannot_paste(ui.ctx(), label, name);
        }
        set
    }
}

/// What a field's code says of it: its info (`game_state::field_info`), the kind of data
/// asset it names (`@DataOf`) and the game component the objects it takes have
/// (`@OnlyWith`).
#[derive(Clone, Debug, Default, PartialEq)]
struct Said {
    info: FieldInfo,
    data: Option<&'static str>,
    only_with: Option<&'static str>,
}

impl Said {
    fn of(attributes: &CustomAttributes, docs: Option<&str>) -> Self {
        let data = attributes.get::<DataOf>().map(|DataOf(kind)| *kind);
        let only_with = attributes.get::<OnlyWith>().map(|OnlyWith(component)| *component);
        Self { info: field_info(attributes, docs), data, only_with }
    }
}

/// The fields of `value` (a struct, or an enum's variant) as a class's are listed:
/// numbers, bools, texts, objects (`Entity`, an `Option` of one, by `names`) and lists
/// of them with their defaults (from `default`, the same type's), and what the code says
/// of each (`game_state::field_info`, a data asset's kind, the component the objects it
/// takes have); with each field's key by its place: its name, or its place's number in a
/// tuple variant (shown "Value", or "Value 1", "Value 2"...), and what its code says. A
/// field that says no asset or data kind, unit or limits has `carried`'s.
fn field_list(value: &dyn PartialReflect, default: &dyn PartialReflect, carried: &Said, names: Names) -> (FieldList, Vec<(String, Said)>) {
    let mut list = FieldList::default();
    let count = field_count(value);
    let saids = field_saids(value);
    let keys = (0..count)
        .map(|i| {
            let name = field_name(value, i);
            let key = name.map_or_else(|| i.to_string(), str::to_owned);
            let mut said = saids.get(i).cloned().unwrap_or_default();
            let info = &mut said.info;
            if name.is_none() && info.display_name.is_empty() {
                info.display_name = if count == 1 { "Value".to_owned() } else { format!("Value {}", i + 1) };
            }
            info.asset = info.asset.or(carried.info.asset);
            if info.units.is_none() {
                info.units = carried.info.units;
            }
            if (info.clamp_min, info.clamp_max) == (None, None) {
                (info.clamp_min, info.clamp_max) = (carried.info.clamp_min, carried.info.clamp_max);
            }
            said.data = said.data.or(carried.data);
            if let Some((usual, kind)) = field_at(default, i).and_then(|field| simple_value(field, names)) {
                list.defaults.push((key.clone(), usual.clone()));
                // A text naming a data asset, or a list of them: a class's `DataRef`.
                let text = matches!(usual, Value::String(_)) || kind == Some(FieldKind::Text);
                let data = said.data.filter(|_| text && field_at(default, i).is_some_and(|field| !names_an_object(field)));
                if let Some(data) = data {
                    list.data.insert(key.clone(), data.to_owned());
                }
                if let Some(kind) = kind {
                    list.arrays.insert(key.clone(), if data.is_some() { FieldKind::Data } else { kind });
                }
                // An object of the level, as a class's `ObjectRef`: any, or only those with
                // the component it says.
                if kind.unwrap_or(FieldKind::Object) == FieldKind::Object && field_at(default, i).is_some_and(names_an_object) {
                    list.objects.insert(key.clone(), said.only_with.map(super::with_component).unwrap_or_default());
                }
            }
            if said.info != FieldInfo::NONE {
                list.info.insert(key.clone(), said.info.clone());
            }
            (key, said)
        })
        .collect();
    (list, keys)
}

/// What the code says of each field of `value` (a struct, or an enum's variant), by
/// its place.
fn field_saids(value: &dyn PartialReflect) -> Vec<Said> {
    let of_named = |field: &NamedField| Said::of(field.custom_attributes(), field.docs());
    let of_unnamed = |field: &UnnamedField| Said::of(field.custom_attributes(), field.docs());
    match (value.get_represented_type_info(), value.reflect_ref()) {
        (Some(TypeInfo::Struct(info)), _) => info.iter().map(of_named).collect(),
        (Some(TypeInfo::Enum(info)), ReflectRef::Enum(now)) => match info.variant(now.variant_name()) {
            Some(VariantInfo::Struct(variant)) => variant.iter().map(of_named).collect(),
            Some(VariantInfo::Tuple(variant)) => variant.iter().map(of_unnamed).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// How many fields a struct, or an enum's variant, has.
fn field_count(value: &dyn PartialReflect) -> usize {
    match value.reflect_ref() {
        ReflectRef::Struct(fields) => fields.field_len(),
        ReflectRef::Enum(variant) => variant.field_len(),
        _ => 0,
    }
}

fn field_name(value: &dyn PartialReflect, i: usize) -> Option<&str> {
    match value.reflect_ref() {
        ReflectRef::Struct(fields) => fields.name_at(i),
        ReflectRef::Enum(variant) => variant.name_at(i),
        _ => None,
    }
}

/// A struct variant's field by its name: Bevy 0.16's `DynamicEnum` (a variant made
/// with its fields' defaults) only finds a tuple variant's by place.
fn field_at(value: &dyn PartialReflect, i: usize) -> Option<&dyn PartialReflect> {
    match value.reflect_ref() {
        ReflectRef::Struct(fields) => fields.field_at(i),
        ReflectRef::Enum(variant) => match variant.name_at(i) {
            Some(name) => variant.field(name),
            None => variant.field_at(i),
        },
        _ => None,
    }
}

fn field_at_mut(value: &mut dyn PartialReflect, i: usize) -> Option<&mut dyn PartialReflect> {
    match value.reflect_mut() {
        ReflectMut::Struct(fields) => fields.field_at_mut(i),
        ReflectMut::Enum(variant) => match variant.name_at(i).map(str::to_owned) {
            Some(name) => variant.field_mut(&name),
            None => variant.field_at_mut(i),
        },
        _ => None,
    }
}

/// Whether a field shows rows of its own under its row: a struct, an enum's variant
/// with fields, an `Option`'s value (not a vector, a rotation, a colour or an
/// `Option<Entity>`).
fn has_rows_inside(field: &dyn PartialReflect) -> bool {
    let shown_whole = vector_of(field).is_some() || colour_of(field).is_some() || field.try_downcast_ref::<Quat>().is_some() || names_an_object(field);
    !shown_whole && matches!(field.reflect_ref(), ReflectRef::Struct(_) | ReflectRef::Enum(_))
}

/// The enum `field` as the variant `name` with its fields' types' defaults, of its own
/// type as far as it can be (a clone, else made by its type's `FromReflect`), so a
/// `Vec3`, `Quat` or `Color` in it is still one: Bevy 0.16's `to_dynamic` makes them
/// dynamic structs and enums, which their rows don't take. A dynamic copy where neither
/// works.
fn variant_default(field: &dyn PartialReflect, name: &str, types: &TypeRegistry) -> Box<dyn PartialReflect> {
    let mut made = of_own_type(field, types).map_or_else(|| field.to_dynamic(), |own| own.into_partial_reflect());
    set_variant(made.as_mut(), name, types);
    made
}

/// `value` as a value of its own type: a clone, else made by its type's `FromReflect`;
/// none where neither works.
fn of_own_type(value: &dyn PartialReflect, types: &TypeRegistry) -> Option<Box<dyn Reflect>> {
    if let Ok(clone) = value.reflect_clone() {
        return Some(clone);
    }
    let info = value.get_represented_type_info()?;
    types.get_type_data::<ReflectFromReflect>(info.type_id())?.from_reflect(value)
}

/// How a list's items (or a map's values) are shown.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ItemRows {
    /// Folded, each struct's fields' rows under it once unfolded.
    Folded,
    /// Whole on its row: a vector, a rotation, a colour, an enum or an `Option`.
    Whole,
    /// A number, a bool, a text or an object, as a class array's elements (a map's
    /// values; a list of them is a class array).
    Simple,
}

/// What a list's or a map's field says that its items' rows say too: its asset or data
/// kind (reaching an enum's variants' texts), and for `Option` items (`like`) their
/// values' unit and limits, as an `Option` field's.
fn carried_into_items(info: &FieldInfo, said: &Said, like: &dyn PartialReflect) -> Said {
    let info = match is_option(like) {
        true => FieldInfo { units: info.units, clamp_min: info.clamp_min, clamp_max: info.clamp_max, asset: info.asset, ..FieldInfo::NONE },
        false => FieldInfo { asset: info.asset, ..FieldInfo::NONE },
    };
    Said { info, data: said.data, only_with: None }
}

/// How a map's values of the type `value` are shown; none for those without rows (lists,
/// maps, sets, arrays).
fn value_rows(value: &TypeInfo) -> Option<ItemRows> {
    let ty = value.type_id();
    match value {
        _ if kind_of(ty).is_some() => Some(ItemRows::Simple),
        _ if shown_whole().contains(&ty) => Some(ItemRows::Whole),
        TypeInfo::Struct(_) => Some(ItemRows::Folded),
        TypeInfo::Enum(_) => Some(ItemRows::Whole),
        _ => None,
    }
}

/// Whether a map's keys of the type `key` are edited in its entries' name column: a
/// text, a whole number, a bool, an enum without fields (not an `Option`).
fn key_shown(key: &TypeInfo) -> bool {
    let ty = key.type_id();
    match key {
        TypeInfo::Enum(info) => !is_option_type(info.type_path()) && info.iter().all(|variant| matches!(variant, VariantInfo::Unit(_))),
        _ => ty == TypeId::of::<String>() || ty == TypeId::of::<bool>() || whole_types().contains(&ty),
    }
}

/// How wide a map's key box is, in the name column.
const KEY_WIDTH: f32 = 96.0;

/// The types of structs and enums shown whole on one row, as a field of them is.
fn shown_whole() -> [TypeId; 6] {
    [TypeId::of::<Vec2>(), TypeId::of::<Vec3>(), TypeId::of::<Quat>(), TypeId::of::<Color>(), TypeId::of::<Srgba>(), TypeId::of::<LinearRgba>()]
}

/// How the items of the list `field` are shown, and what an item added to it is: its
/// type's default, else made of its fields' types' defaults (an enum: its first
/// variant's), of its own type (never a dynamic copy, which a struct's rows of a `Vec3`
/// or a colour don't take). None for a list of anything else (numbers, texts, objects:
/// class fields' own rows; lists, maps).
fn list_items(field: &dyn PartialReflect, types: &TypeRegistry) -> Option<(ItemRows, Box<dyn Reflect>)> {
    let Some(TypeInfo::List(list)) = field.get_represented_type_info() else { return None };
    let item = list.item_info()?;
    let rows = match item {
        _ if shown_whole().contains(&item.type_id()) => ItemRows::Whole,
        TypeInfo::Struct(_) => ItemRows::Folded,
        TypeInfo::Enum(_) => ItemRows::Whole,
        _ => return None,
    };
    Some((rows, new_item(item, types)?))
}

/// A value of the type `item`: its type's default (an `Entity` none), else made of its
/// fields' types' defaults (an enum's first variant), by its type's `FromReflect`.
fn new_item(item: &'static TypeInfo, types: &TypeRegistry) -> Option<Box<dyn Reflect>> {
    if let Some(default) = types.get_type_data::<ReflectDefault>(item.type_id()) {
        return Some(default.default());
    }
    if item.type_id() == TypeId::of::<Entity>() {
        return Some(Box::new(Entity::PLACEHOLDER));
    }
    let default_of = |ty: TypeId| Some(types.get_type_data::<ReflectDefault>(ty)?.default().into_partial_reflect());
    let made: Box<dyn PartialReflect> = match item {
        TypeInfo::Struct(fields) => {
            let mut made = DynamicStruct::default();
            for field in fields.iter() {
                made.insert_boxed(field.name(), default_of(field.type_id())?);
            }
            made.set_represented_type(Some(item));
            Box::new(made)
        }
        TypeInfo::Enum(info) => {
            let variant = match info.variant_at(0)? {
                VariantInfo::Unit(_) => DynamicVariant::Unit,
                VariantInfo::Tuple(fields) => DynamicVariant::Tuple(DynamicTuple::from_iter(fields.iter().map(|f| default_of(f.type_id())).collect::<Option<Vec<_>>>()?)),
                VariantInfo::Struct(fields) => DynamicVariant::Struct(fields.iter().try_fold(DynamicStruct::default(), |mut made, f| {
                    made.insert_boxed(f.name(), default_of(f.type_id())?);
                    Some(made)
                })?),
            };
            let mut made = DynamicEnum::new(info.variant_names()[0], variant);
            made.set_represented_type(Some(item));
            Box::new(made)
        }
        _ => return None,
    };
    types.get_type_data::<ReflectFromReflect>(item.type_id())?.from_reflect(made.as_ref())
}

/// The numbers a value shown whole on one row has, as its row shows and copies them: a
/// vector's, a rotation's X, Y and Z in degrees, a colour's red, green, blue and alpha in
/// sRGB. None for anything else.
fn row_numbers(value: &dyn PartialReflect) -> Option<Vec<f32>> {
    if let Some(rotation) = value.try_downcast_ref::<Quat>() {
        return Some(degrees(rotation).to_vec());
    }
    match vector_of(value) {
        Some(Vector::Two(v)) => Some(v.to_vec()),
        Some(Vector::Three(v)) => Some(v.to_vec()),
        None => colour_of(value).map(|colour| colour.to_vec()),
    }
}

/// Sets a value shown whole on one row to `numbers` ([`row_numbers`]); false where
/// they're not as many as it has.
fn set_row_numbers(value: &mut dyn PartialReflect, numbers: &[f32]) -> bool {
    match (row_numbers(value).map(|was| was.len()), numbers) {
        (Some(3), &[x, y, z]) if value.try_downcast_ref::<Quat>().is_some() => {
            let [x, y, z] = [x, y, z].map(f32::to_radians);
            value.try_apply(&Quat::from_euler(EulerRot::YXZ, y, x, z)).is_ok()
        }
        (Some(3), &[x, y, z]) if vector_of(value).is_some() => value.try_apply(&Vec3::new(x, y, z)).is_ok(),
        (Some(2), &[x, y]) => value.try_apply(&Vec2::new(x, y)).is_ok(),
        (Some(4), &[r, g, b, a]) => set_colour(value, [r, g, b, a]),
        _ => false,
    }
}

/// `numbers` as a row of them copies them (a Location's `(1.0,2.0,0.0)`).
fn numbers_text(numbers: &[f32]) -> Option<String> {
    match *numbers {
        [x, y] => ron::to_string(&[x, y]).ok(),
        [x, y, z] => ron::to_string(&[x, y, z]).ok(),
        [r, g, b, a] => ron::to_string(&[r, g, b, a]).ok(),
        _ => None,
    }
}

/// `text` read as `count` numbers, as [`numbers_text`] writes them.
fn read_numbers(text: &str, count: usize) -> Option<Vec<f32>> {
    match count {
        2 => ron::from_str::<[f32; 2]>(text).ok().map(Vec::from),
        3 => ron::from_str::<[f32; 3]>(text).ok().map(Vec::from),
        4 => ron::from_str::<[f32; 4]>(text).ok().map(Vec::from),
        _ => None,
    }
}

/// `text` read as a list of rows of `count` numbers each (`[(1.0,2.0,0.0),(...)]`).
fn read_number_lists(text: &str, count: usize) -> Option<Vec<Vec<f32>>> {
    fn each<const N: usize>(items: Vec<[f32; N]>) -> Vec<Vec<f32>> {
        items.into_iter().map(Vec::from).collect()
    }
    match count {
        2 => ron::from_str::<Vec<[f32; 2]>>(text).ok().map(each),
        3 => ron::from_str::<Vec<[f32; 3]>>(text).ok().map(each),
        4 => ron::from_str::<Vec<[f32; 4]>>(text).ok().map(each),
        _ => None,
    }
}

/// How many fields an item of a list of structs has, as its row says it.
fn fields_text(count: usize) -> String {
    match count {
        1 => "1 field".to_owned(),
        n => format!("{n} fields"),
    }
}

/// An item of a game component's list of structs, vectors, rotations, colours or enums,
/// as an array's rows edit it: its value, of its own type, copied and pasted as the level
/// writes it (Bevy's reflection with the program's `types`), a vector, rotation or colour
/// as its row's numbers.
struct ListItem<'a> {
    value: Box<dyn PartialReflect>,
    types: &'a TypeRegistry,
}

impl<'a> ListItem<'a> {
    /// `value` of its own type; none where it can't be had so.
    fn of(value: &dyn PartialReflect, types: &'a TypeRegistry) -> Option<Self> {
        Some(ListItem { value: of_own_type(value, types)?.into_partial_reflect(), types })
    }

    /// The items of the list `list`; none where one can't be had of its own type.
    fn all(list: &dyn PartialReflect, types: &'a TypeRegistry) -> Option<Vec<Self>> {
        let ReflectRef::List(list) = list.reflect_ref() else { return None };
        list.iter().map(|item| Self::of(item, types)).collect()
    }

    /// Makes the list `field` `items`, if each is of its items' type (so it can't
    /// fail); gives whether it did.
    fn set_all(field: &mut dyn PartialReflect, items: Vec<Self>) -> bool {
        let Some(TypeInfo::List(info)) = field.get_represented_type_info() else { return false };
        let own = |item: &Self| item.value.try_as_reflect().is_some() && item.value.get_represented_type_info().map(TypeInfo::type_id) == Some(info.item_ty().id());
        if !items.iter().all(own) {
            warn!("{} can't be set: an item isn't of its type", info.type_path());
            return false;
        }
        let ReflectMut::List(list) = field.reflect_mut() else { return false };
        while list.pop().is_some() {}
        items.into_iter().for_each(|item| list.push(item.value));
        true
    }

    fn registration(&self) -> Option<&'a TypeRegistration> {
        self.types.get(self.value.get_represented_type_info()?.type_id())
    }
}

/// `text` read by `seed`, all of it.
fn read_all<V>(text: &str, seed: impl for<'de> DeserializeSeed<'de, Value = V>) -> Option<V> {
    let mut reader = ron::Deserializer::from_str(text).ok()?;
    let read = seed.deserialize(&mut reader).ok()?;
    reader.end().ok()?;
    Some(read)
}

impl Clone for ListItem<'_> {
    fn clone(&self) -> Self {
        let value = of_own_type(self.value.as_ref(), self.types).map_or_else(|| self.value.to_dynamic(), |own| own.into_partial_reflect());
        Self { value, types: self.types }
    }
}

impl PartialEq for ListItem<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.value.reflect_partial_eq(other.value.as_ref()).unwrap_or_else(|| self.clipboard_text() == other.clipboard_text())
    }
}

/// A vector, rotation or colour is copied as its row's numbers are (`(1.0,2.0,0.0)`, as a
/// Location or a colour's field), so it's pasted into one and from one.
impl RowValue for ListItem<'_> {
    fn clipboard_text(&self) -> String {
        if let Some(text) = row_numbers(self.value.as_ref()).and_then(|numbers| numbers_text(&numbers)) {
            return text;
        }
        ron::to_string(&TypedReflectSerializer::new(self.value.as_ref(), self.types)).unwrap_or_default()
    }

    fn from_clipboard(&self, text: &str) -> Option<Self> {
        if let Some(numbers) = row_numbers(self.value.as_ref()).and_then(|was| read_numbers(text, was.len())) {
            let mut pasted = self.clone();
            return set_row_numbers(pasted.value.as_mut(), &numbers).then_some(pasted);
        }
        if let Some(read) = read_all(text, TypedReflectDeserializer::new(self.registration()?, self.types)) {
            return Some(Self { value: of_own_type(read.as_ref(), self.types)?.into_partial_reflect(), types: self.types });
        }
        // A text as words, as a class's text row takes it.
        if self.value.try_downcast_ref::<String>().is_some() {
            return Some(Self { value: Box::new(text.trim().to_owned()), types: self.types });
        }
        // An enum (not a colour) by its variant's name alone, as an enum's own row copies
        // it: its fields their types' defaults.
        let mut pasted = self.clone();
        let name = text.trim().trim_matches('"');
        let an_enum = variant_of(self.value.as_ref()).is_some() && row_numbers(self.value.as_ref()).is_none();
        (an_enum && set_variant(pasted.value.as_mut(), name, self.types)).then_some(pasted)
    }
}

impl Element for ListItem<'_> {
    fn items_text(items: &[Self]) -> String {
        format!("[{}]", items.iter().map(RowValue::clipboard_text).collect::<Vec<_>>().join(","))
    }

    fn read_items(like: &Self, text: &str) -> Option<Vec<Self>> {
        if let Some(lists) = row_numbers(like.value.as_ref()).and_then(|was| read_number_lists(text, was.len())) {
            let item = |numbers: &Vec<f32>| {
                let mut item = like.clone();
                set_row_numbers(item.value.as_mut(), numbers).then_some(item)
            };
            return lists.iter().map(item).collect();
        }
        let read = read_all(text, Items { registration: like.registration()?, types: like.types })?;
        read.iter().map(|item| Some(Self { value: of_own_type(item.as_ref(), like.types)?.into_partial_reflect(), types: like.types })).collect()
    }
}

/// An entry of a game component's map, as its rows edit it (`map_field`): its key and
/// value, each of its own type, and the map's type, for reading a whole map pasted. Its
/// value is copied and pasted as a list's item is, the whole map as the level writes it
/// (`{"Calm":On,"Dark":Off}`).
#[derive(Clone)]
struct MapEntry<'a> {
    key: ListItem<'a>,
    value: ListItem<'a>,
    map: TypeId,
}

impl<'a> MapEntry<'a> {
    /// The entries of the map `map` in its keys' order (a text's, a number's, an enum's
    /// variants'); none where one can't be had of its own types.
    fn all(map: &dyn PartialReflect, types: &'a TypeRegistry) -> Option<Vec<Self>> {
        let ty = map.get_represented_type_info()?.type_id();
        Self::of_map(map, ty, types)
    }

    /// [`Self::all`] of a map of the type `ty` (one read from text is a dynamic one).
    fn of_map(map: &dyn PartialReflect, ty: TypeId, types: &'a TypeRegistry) -> Option<Vec<Self>> {
        let ReflectRef::Map(entries) = map.reflect_ref() else { return None };
        let mut all = entries.iter().map(|(key, value)| Some(MapEntry { key: ListItem::of(key, types)?, value: ListItem::of(value, types)?, map: ty })).collect::<Option<Vec<_>>>()?;
        all.sort_by_cached_key(|entry| key_order(entry.key.value.as_ref()));
        Some(all)
    }

    /// Makes the map `field` hold `entries` (only those), if each key and value is of its
    /// type (so it can't fail); gives whether it did.
    fn set_all(field: &mut dyn PartialReflect, entries: Vec<Self>) -> bool {
        let Some(TypeInfo::Map(info)) = field.get_represented_type_info() else { return false };
        let own = |item: &ListItem, ty: TypeId| item.value.try_as_reflect().is_some() && item.value.get_represented_type_info().map(TypeInfo::type_id) == Some(ty);
        if !entries.iter().all(|entry| own(&entry.key, info.key_ty().id()) && own(&entry.value, info.value_ty().id())) {
            warn!("{} can't be set: an entry isn't of its types", info.type_path());
            return false;
        }
        let ReflectMut::Map(map) = field.reflect_mut() else { return false };
        drop(map.drain());
        for entry in entries {
            map.insert_boxed(entry.key.value, entry.value.value);
        }
        true
    }

    /// As the level writes it.
    fn written(item: &ListItem) -> String {
        ron::to_string(&TypedReflectSerializer::new(item.value.as_ref(), item.types)).unwrap_or_default()
    }
}

/// Where a map's key goes among the others: by its variant's place (an enum), else by its
/// value (a text's letters, a number).
fn key_order(key: &dyn PartialReflect) -> (usize, Value) {
    let variant = match (key.get_represented_type_info(), variant_of(key)) {
        (Some(TypeInfo::Enum(info)), Some(name)) => info.index_of(&name).unwrap_or(0),
        _ => 0,
    };
    (variant, scalar_value(key, Names(&[])).unwrap_or(Value::Unit))
}

/// The name after `name`, as Duplicate names a copy: "Lamp" → "Lamp 2" → "Lamp 3".
fn next_name(name: &str) -> String {
    match name.rsplit_once(' ').and_then(|(base, n)| Some((base, n.parse::<u64>().ok()?.checked_add(1)?))) {
        Some((base, n)) => format!("{base} {n}"),
        None => format!("{name} 2").trim_start().to_owned(),
    }
}

impl PartialEq for MapEntry<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.value == other.value
    }
}

/// Its value is copied and pasted, under its own key.
impl RowValue for MapEntry<'_> {
    fn clipboard_text(&self) -> String {
        self.value.clipboard_text()
    }

    fn from_clipboard(&self, text: &str) -> Option<Self> {
        Some(Self { value: self.value.from_clipboard(text)?, ..self.clone() })
    }
}

/// The whole map as the level writes it: `{key: value, ...}`.
impl Element for MapEntry<'_> {
    fn items_text(items: &[Self]) -> String {
        let entries: Vec<String> = items.iter().map(|entry| format!("{}:{}", Self::written(&entry.key), Self::written(&entry.value))).collect();
        format!("{{{}}}", entries.join(","))
    }

    fn read_items(like: &Self, text: &str) -> Option<Vec<Self>> {
        let types = like.key.types;
        let read = read_all(text, TypedReflectDeserializer::new(types.get(like.map)?, types))?;
        Self::of_map(read.as_ref(), like.map, types)
    }
}

impl Entry for MapEntry<'_> {
    fn same_key(&self, other: &Self) -> bool {
        self.key == other.key
    }

    fn key_text(&self) -> String {
        Self::written(&self.key)
    }

    fn next_key(&self) -> Option<Self> {
        let mut next = self.clone();
        let key = next.key.value.as_mut();
        if let Some(name) = key.try_downcast_mut::<String>() {
            *name = next_name(name);
        } else if let Some(on) = key.try_downcast_mut::<bool>() {
            *on = !*on;
        } else if let (Some(variants), Some(now)) = (variants_of(key), variant_of(key)) {
            let at = variants.iter().position(|variant| *variant == now)?;
            set_variant(key, variants[(at + 1) % variants.len()], self.key.types).then_some(())?;
        } else {
            let Some(Value::Number(Number::Integer(n))) = scalar_value(key, Names(&[])) else { return None };
            // Past the most its type holds: none.
            let after = Value::Number(Number::Integer(n.checked_add(1)?));
            if !set_simple(key, &after, Names(&[])) || scalar_value(key, Names(&[])) != Some(after) {
                return None;
            }
        }
        Some(next)
    }

    fn with_value_of(&self, other: &Self) -> Self {
        Self { value: other.value.clone(), ..self.clone() }
    }
}

/// Reads a list of values of one type (`registration`) by Bevy's reflection.
#[derive(Clone, Copy)]
struct Items<'a> {
    registration: &'a TypeRegistration,
    types: &'a TypeRegistry,
}

impl<'de> DeserializeSeed<'de> for Items<'_> {
    type Value = Vec<Box<dyn PartialReflect>>;

    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Items<'_> {
    type Value = Vec<Box<dyn PartialReflect>>;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a list")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(TypedReflectDeserializer::new(self.registration, self.types))? {
            items.push(item);
        }
        Ok(items)
    }
}

/// The variant an enum is.
fn variant_of(value: &dyn PartialReflect) -> Option<String> {
    match value.reflect_ref() {
        ReflectRef::Enum(value) => Some(value.variant_name().to_owned()),
        _ => None,
    }
}

/// Whether it's an `Option`.
fn is_option(field: &dyn PartialReflect) -> bool {
    matches!(field.get_represented_type_info(), Some(TypeInfo::Enum(info)) if is_option_type(info.type_path()))
}

/// Whether the type of that path is an `Option`.
fn is_option_type(path: &str) -> bool {
    path.starts_with("core::option::Option<")
}

/// A rotation's X, Y and Z in degrees, as an object's Rotation shows them.
fn degrees(rotation: &Quat) -> [f32; 3] {
    let (y, x, z) = rotation.to_euler(EulerRot::YXZ);
    // Without -0.0 and 89.99999.
    [x, y, z].map(|a| (a.to_degrees() * 1000.0).round() / 1000.0 + 0.0)
}

/// A number, a check box's bool, a text or an object's name (`names`) as class fields
/// keep it (`ron::Value`), or a list of them with its elements' kind.
fn simple_value(field: &dyn PartialReflect, names: Names) -> Option<(Value, Option<FieldKind>)> {
    if let ReflectRef::List(list) = field.reflect_ref() {
        let kind = kind_of(item_type(field)?)?;
        let items = list.iter().map(|item| scalar_value(item, names)).collect::<Option<Vec<_>>>()?;
        return Some((Value::Seq(items), Some(kind)));
    }
    Some((scalar_value(field, names)?, None))
}

/// The level's objects by entity and name, for `Entity` fields: each shown and chosen
/// by its object's name as a class's object field is ("" for none), a name the level
/// hasn't got (`missing_object`) by that name.
#[derive(Clone, Copy)]
struct Names<'a>(&'a [(Candidate, String, Vec<&'static str>)]);

impl Names<'_> {
    fn name(self, entity: Entity) -> String {
        if entity == Entity::PLACEHOLDER {
            return String::new();
        }
        let object = self.0.iter().find(|(object, _, _)| object.entity == entity).map(|(object, _, _)| object.name.clone());
        object.or_else(|| missing_object_name(entity)).unwrap_or_default()
    }

    /// The first of that name, as the level finds it.
    fn entity(self, name: &str) -> Entity {
        let objects = self.0.iter().filter(|(object, _, _)| object.name == name);
        objects.map(|(object, _, _)| object.entity).min().unwrap_or_else(|| missing_object(name))
    }
}

/// Whether it's an object of the level: an `Entity`, an `Option` of one or a list of
/// either.
fn names_an_object(field: &dyn PartialReflect) -> bool {
    let objects = [TypeId::of::<Entity>(), TypeId::of::<Option<Entity>>()];
    let ty = field.get_represented_type_info().map(TypeInfo::type_id);
    ty.is_some_and(|ty| objects.contains(&ty)) || item_type(field).is_some_and(|item| objects.contains(&item))
}

/// What a list's elements are.
fn item_type(list: &dyn PartialReflect) -> Option<TypeId> {
    match list.get_represented_type_info()? {
        TypeInfo::List(info) => Some(info.item_ty().id()),
        _ => None,
    }
}

/// The kind of class field a value of `ty` is.
fn kind_of(ty: TypeId) -> Option<FieldKind> {
    if [TypeId::of::<f32>(), TypeId::of::<f64>()].contains(&ty) {
        Some(FieldKind::Float)
    } else if whole_types().contains(&ty) {
        Some(FieldKind::Int)
    } else if ty == TypeId::of::<bool>() {
        Some(FieldKind::Bool)
    } else if ty == TypeId::of::<String>() {
        Some(FieldKind::Text)
    } else if ty == TypeId::of::<Entity>() || ty == TypeId::of::<Option<Entity>>() {
        // A list of `Option`s of them: "" for none.
        Some(FieldKind::Object)
    } else {
        None
    }
}

/// The whole numbers' types.
fn whole_types() -> [TypeId; 10] {
    [
        TypeId::of::<i8>(),
        TypeId::of::<i16>(),
        TypeId::of::<i32>(),
        TypeId::of::<i64>(),
        TypeId::of::<isize>(),
        TypeId::of::<u8>(),
        TypeId::of::<u16>(),
        TypeId::of::<u32>(),
        TypeId::of::<u64>(),
        TypeId::of::<usize>(),
    ]
}

fn scalar_value(field: &dyn PartialReflect, names: Names) -> Option<Value> {
    if let Some(entity) = field.try_downcast_ref::<Entity>() {
        return Some(Value::String(names.name(*entity)));
    }
    if field.get_represented_type_info().map(TypeInfo::type_id) == Some(TypeId::of::<Option<Entity>>()) {
        let ReflectRef::Enum(option) = field.reflect_ref() else { return None };
        let entity = option.field_at(0).and_then(|value| value.try_downcast_ref::<Entity>()).copied();
        return Some(Value::String(entity.map(|entity| names.name(entity)).unwrap_or_default()));
    }
    // An `f32` as it reads (0.1, not 0.10000000149).
    if let Some(n) = field.try_downcast_ref::<f32>() {
        return Some(Value::Number(Number::new(n.to_string().parse::<f64>().ok()?)));
    }
    if let Some(n) = field.try_downcast_ref::<f64>() {
        return Some(Value::Number(Number::new(*n)));
    }
    macro_rules! whole {
        ($($t:ty)*) => {$(
            if let Some(n) = field.try_downcast_ref::<$t>() {
                return Some(Value::Number(Number::Integer(i64::try_from(*n).unwrap_or(i64::MAX))));
            }
        )*};
    }
    whole!(i8 i16 i32 i64 isize u8 u16 u32 u64 usize);
    if let Some(b) = field.try_downcast_ref::<bool>() {
        return Some(Value::Bool(*b));
    }
    field.try_downcast_ref::<String>().map(|text| Value::String(text.clone()))
}

/// `value` as a value of `ty` (a number of that type, kept within what it can hold; an
/// object by its name).
fn reflect_value(ty: TypeId, value: &Value, names: Names) -> Option<Box<dyn PartialReflect>> {
    match value {
        Value::String(name) if ty == TypeId::of::<Entity>() => Some(Box::new(names.entity(name))),
        Value::String(name) if ty == TypeId::of::<Option<Entity>>() => Some(Box::new((!name.is_empty()).then(|| names.entity(name)))),
        Value::Bool(b) if ty == TypeId::of::<bool>() => Some(Box::new(*b)),
        Value::String(text) if ty == TypeId::of::<String>() => Some(Box::new(text.clone())),
        Value::Number(n) => {
            if ty == TypeId::of::<f32>() {
                return Some(Box::new(n.into_f64() as f32));
            }
            if ty == TypeId::of::<f64>() {
                return Some(Box::new(n.into_f64()));
            }
            let whole = match n {
                Number::Integer(n) => i128::from(*n),
                n => n.into_f64().round() as i128,
            };
            macro_rules! whole {
                ($($t:ty)*) => {$(
                    if ty == TypeId::of::<$t>() {
                        return Some(Box::new(whole.clamp(<$t>::MIN as i128, <$t>::MAX as i128) as $t));
                    }
                )*};
            }
            whole!(i8 i16 i32 i64 isize u8 u16 u32 u64 usize);
            None
        }
        _ => None,
    }
}

/// Sets a number, bool, text, object (by `names`) or list of them to `value`; false if
/// it can't be.
fn set_simple(field: &mut dyn PartialReflect, value: &Value, names: Names) -> bool {
    if let Some(item) = item_type(field) {
        let Value::Seq(items) = value else { return false };
        let Some(items) = items.iter().map(|item_value| reflect_value(item, item_value, names)).collect::<Option<Vec<_>>>() else { return false };
        let ReflectMut::List(list) = field.reflect_mut() else { return false };
        while list.pop().is_some() {}
        items.into_iter().for_each(|item| list.push(item));
        return true;
    }
    let Some(ty) = field.get_represented_type_info().map(TypeInfo::type_id) else { return false };
    reflect_value(ty, value, names).is_some_and(|new| field.try_apply(new.as_ref()).is_ok())
}

/// An enum's variants, by name.
fn variants_of(field: &dyn PartialReflect) -> Option<&'static [&'static str]> {
    match field.get_represented_type_info()? {
        TypeInfo::Enum(info) => Some(info.variant_names()),
        _ => None,
    }
}

/// Makes an enum the variant `name`, its fields (if it has any) their types' defaults;
/// false if there's no such variant, or a field's type has no default.
fn set_variant(field: &mut dyn PartialReflect, name: &str, types: &TypeRegistry) -> bool {
    let Some(TypeInfo::Enum(info)) = field.get_represented_type_info() else { return false };
    let default_of = |ty: TypeId| Some(types.get_type_data::<ReflectDefault>(ty)?.default().into_partial_reflect());
    let variant = match info.variant(name) {
        Some(VariantInfo::Unit(_)) => Some(DynamicVariant::Unit),
        Some(VariantInfo::Tuple(fields)) => fields
            .iter()
            .map(|f| default_of(f.type_id()))
            .collect::<Option<Vec<_>>>()
            .map(|values| DynamicVariant::Tuple(DynamicTuple::from_iter(values))),
        Some(VariantInfo::Struct(fields)) => fields.iter().try_fold(DynamicStruct::default(), |mut made, f| {
            made.insert_boxed(f.name(), default_of(f.type_id())?);
            Some(made)
        }).map(DynamicVariant::Struct),
        None => None,
    };
    variant.is_some_and(|variant| field.try_apply(&DynamicEnum::new(name, variant)).is_ok())
}

/// A `Vec2`'s or `Vec3`'s numbers, copied and pasted as a Location's are (`(1.0, 2.0, 0.0)`).
#[derive(Clone, Copy)]
enum Vector {
    Two([f32; 2]),
    Three([f32; 3]),
}

fn vector_of(field: &dyn PartialReflect) -> Option<Vector> {
    if let Some(v) = field.try_downcast_ref::<Vec3>() {
        return Some(Vector::Three(v.to_array()));
    }
    field.try_downcast_ref::<Vec2>().map(|v| Vector::Two(v.to_array()))
}

/// A `Color`'s, `Srgba`'s or `LinearRgba`'s red, green, blue and alpha, in sRGB as the
/// colour picker shows them.
fn colour_of(field: &dyn PartialReflect) -> Option<[f32; 4]> {
    if let Some(colour) = field.try_downcast_ref::<Color>() {
        return Some(colour.to_srgba().to_f32_array());
    }
    if let Some(colour) = field.try_downcast_ref::<Srgba>() {
        return Some(colour.to_f32_array());
    }
    field.try_downcast_ref::<LinearRgba>().map(|colour| Srgba::from(*colour).to_f32_array())
}

/// Sets a colour to `srgba`, kept in the colour space it was in.
fn set_colour(field: &mut dyn PartialReflect, srgba: [f32; 4]) -> bool {
    let srgba = Srgba::from_f32_array(srgba);
    if let Some(colour) = field.try_downcast_mut::<Color>() {
        *colour = match *colour {
            Color::LinearRgba(_) => Color::LinearRgba(srgba.into()),
            _ => Color::Srgba(srgba),
        };
        return true;
    }
    if let Some(colour) = field.try_downcast_mut::<Srgba>() {
        *colour = srgba;
        return true;
    }
    field.try_downcast_mut::<LinearRgba>().map(|colour| *colour = srgba.into()).is_some()
}

/// What another selected object's game components become after the main one's were
/// edited from `before` to `after`: one added is added (where it hasn't one), one taken
/// off is taken off, and of one changed only the fields that changed, where it has it
/// too. As Properties changes only the edited setting of each object selected.
pub(super) fn copy_changes(to: &mut BTreeMap<String, String>, before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) {
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for name in names {
        match (before.get(name), after.get(name)) {
            (Some(_), None) => drop(to.remove(name)),
            (None, Some(text)) => {
                to.entry(name.clone()).or_insert_with(|| text.clone());
            }
            (Some(was), Some(now)) if was != now => {
                let Some(own) = to.get_mut(name) else { continue };
                if let Some(merged) = with_changes(name, own, was, now) {
                    *own = merged;
                }
            }
            _ => {}
        }
    }
}

/// `own` with the fields that differ between `was` and `now` set as in `now`.
fn with_changes(name: &str, own: &str, was: &str, now: &str) -> Option<String> {
    let (mut own, was, now) = (read_game_component(name, own).ok()?, read_game_component(name, was).ok()?, read_game_component(name, now).ok()?);
    let (ReflectMut::Struct(own_fields), ReflectRef::Struct(was), ReflectRef::Struct(now)) = (own.reflect_mut(), was.reflect_ref(), now.reflect_ref()) else {
        return None;
    };
    for i in 0..now.field_len() {
        let (Some(field), Some(new)) = (now.name_at(i), now.field_at(i)) else { continue };
        if was.field(field).and_then(|old| old.reflect_partial_eq(new)) != Some(true) {
            apply_whole(own_fields.field_mut(field)?, new).ok()?;
        }
    }
    write_game_component(own.as_partial_reflect()).ok()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use nos_engine::{
        game_state::{AssetKind, EditableWhen, GameStateAppExt, Unit},
        level::ObjectKind,
    };

    use crate::object_picker::PickerScene;

    use super::*;
    use crate::{
        array_field,
        details::tests::{click_in_panel, on_menu, on_section, panel_frame_input},
        property_menu::Action,
        theme,
    };

    /// A game's component with a field of each kind Properties shows.
    #[derive(Component, Reflect, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Shutter {
        open: bool,
        speed: f32,
        slats: i32,
        label: String,
        stops: Vec<f32>,
        style: ShutterStyle,
        offset: Vec3,
        tint: Color,
        /// A struct inside it: folded, its fields' rows under it.
        rest: Transform,
        /// How far it reaches.
        #[reflect(@Unit::Metres, @0.0..=10.0, @EditableWhen("open"))]
        reach: f32,
        delay: Option<f32>,
        aim: Option<Vec3>,
        glow: Option<Color>,
        /// A list of structs: an array of folded items.
        marks: Vec<Transform>,
        /// A map: a row per entry.
        weights: BTreeMap<String, f32>,
        /// Not one Properties has rows for yet.
        sides: std::collections::HashSet<u32>,
        /// What it shows: a picture's file.
        #[reflect(@AssetKind::Texture)]
        poster: String,
        #[reflect(@AssetKind::Texture)]
        backdrop: Option<String>,
    }

    impl Default for Shutter {
        fn default() -> Self {
            Self {
                open: false,
                speed: 2.0,
                slats: 8,
                label: String::new(),
                stops: vec![0.5],
                style: ShutterStyle::Roll,
                offset: Vec3::ZERO,
                tint: Color::srgb(1.0, 1.0, 1.0),
                rest: Transform::IDENTITY,
                reach: 2.5,
                delay: None,
                aim: None,
                glow: None,
                marks: Vec::new(),
                weights: BTreeMap::new(),
                sides: default(),
                poster: String::new(),
                backdrop: None,
            }
        }
    }

    #[derive(Reflect, Clone, Copy, Debug, PartialEq)]
    enum ShutterStyle {
        Roll,
        Fold { panels: u32 },
        Slide { by: Vec3 },
    }

    fn register() {
        App::new().register_game_component::<Shutter>();
    }

    fn text_of(shutter: &Shutter) -> String {
        write_game_component(shutter.as_partial_reflect()).unwrap()
    }

    fn shutter_of(object: &LevelObjectData) -> Shutter {
        let read = read_game_component("Shutter", &object.game_components["Shutter"]).unwrap();
        read.downcast_ref::<Shutter>().unwrap().clone()
    }

    fn with_shutter(shutter: &Shutter) -> LevelObjectData {
        let mut object = LevelObjectData::new("Window", Transform::IDENTITY, ObjectKind::Empty);
        object.game_components.insert("Shutter".into(), text_of(shutter));
        object
    }

    fn texts(ctx: &egui::Context, files: &Files, draw: impl Fn(&mut Panel, &mut Commands)) -> Vec<String> {
        panel_frame_input(ctx, "", default(), files, &draw);
        panel_frame_input(ctx, "", default(), files, &draw).2.into_iter().map(|(text, _)| text).collect()
    }

    /// Each field a row as a class field's, named as Unreal names a property; an enum
    /// its variant, a struct folded, an `Option` a tick, and a field of a kind without
    /// rows yet "set in code".
    #[test]
    fn a_game_components_fields_show_as_rows() {
        register();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(with_shutter(&Shutter::default()));
        // The app's types, as the editor's: a list of structs' item's default.
        let mut app = App::new();
        app.register_game_component::<Shutter>();
        let files = Files { game_types: app.world().resource::<AppTypeRegistry>().clone(), ..Files::default() };
        let shown = texts(&ctx, &files, |panel, commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands));
        let rows = ["SHUTTER", "Open", "Speed", "Slats", "Label", "Stops", "Style", "Roll", "Offset", "X", "Tint", "Rest", "Reach", "Delay", "Aim", "Glow", "Marks", "0 items", "Weights", "0 entries", "Sides", "set in code"];
        for row in rows {
            assert!(shown.iter().any(|text| text == row), "{row} in {shown:?}");
        }
        for folded in ["Translation", "Value", "Panels"] {
            assert!(!shown.iter().any(|text| text == folded), "{folded} not shown: {shown:?}");
        }
        assert_eq!(shutter_of(&object.borrow()), Shutter::default(), "nothing changed by showing it");
        let words = search_words("Shutter", &object.borrow().game_components["Shutter"]);
        assert!(words.contains("reach") && words.contains("translation"), "found by its struct's fields too: {words}");
    }

    /// What the code says of a field (its `///` comment, `#[reflect(@...)]` unit,
    /// limits and edit condition) is shown as a class field's: the tooltip over its
    /// name, the unit after its number, a paste kept within the limits, greyed out
    /// (not pasted into) while the field it names is off.
    #[test]
    fn a_game_components_field_info_shows_as_a_class_fields() {
        register();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(with_shutter(&Shutter::default()));
        let files = Files::default();
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let shown = panel_frame_input(&ctx, "", default(), &files, draw).2;
        let shown = panel_frame_input(&ctx, "", default(), &files, draw).2.into_iter().chain(shown).collect::<Vec<_>>();
        assert!(shown.iter().any(|(text, _)| text == "2.5 m"), "{shown:?}");
        let at = shown.iter().find(|(text, _)| text == "Reach").unwrap().1.center();
        ctx.style_mut(|style| style.interaction.tooltip_delay = 0.0);
        let hover = || egui::RawInput { events: vec![egui::Event::PointerMoved(at)], ..default() };
        panel_frame_input(&ctx, "", hover(), &files, draw);
        let hovered = panel_frame_input(&ctx, "", hover(), &files, draw).2;
        assert!(hovered.iter().any(|(text, _)| text == "How far it reaches."), "the comment is its tooltip");

        on_menu(&ctx, &files, ("Reach", false), Action::Paste, "5.0", draw);
        assert_eq!(shutter_of(&object.borrow()).reach, 2.5, "greyed out while Open is off");
        on_menu(&ctx, &files, ("Open", false), Action::Paste, "true", draw);
        on_menu(&ctx, &files, ("Reach", false), Action::Paste, "50", draw);
        assert_eq!(shutter_of(&object.borrow()).reach, 10.0, "at most 10");
    }

    /// A struct's fields, an enum variant's and an `Option`'s value are rows under
    /// their field's row, indented, each changed as any row: a struct unfolded, an enum
    /// made the variant with fields, an `Option` ticked and then reset.
    #[test]
    fn rows_inside_a_struct_an_enum_variant_and_an_option() {
        register();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(with_shutter(&Shutter::default()));
        // The app's types, as the editor's: a `Vec3`'s and a `Color`'s defaults for a
        // variant made with them.
        let mut app = App::new();
        app.register_game_component::<Shutter>();
        let files = Files { game_types: app.world().resource::<AppTypeRegistry>().clone(), ..Files::default() };
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let paste = |row: &str, clipboard: &str| drop(on_menu(&ctx, &files, (row, false), Action::Paste, clipboard, draw));
        let drawn = || {
            panel_frame_input(&ctx, "", default(), &files, draw);
            panel_frame_input(&ctx, "", default(), &files, draw).2
        };
        let left_of = |drawn: &[(String, egui::Rect)], text: &str| drawn.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {drawn:?}")).1.left();
        drawn();

        paste("Style", "Fold");
        paste("Panels", "4");
        assert_eq!(shutter_of(&object.borrow()).style, ShutterStyle::Fold { panels: 4 });
        let seen = drawn();
        assert!(left_of(&seen, "Panels") > left_of(&seen, "Style"), "indented under it");

        paste("Delay", "true");
        assert_eq!(shutter_of(&object.borrow()).delay, Some(0.0), "ticked: its type's default");
        paste("Value", "1.5");
        assert_eq!(shutter_of(&object.borrow()).delay, Some(1.5));
        on_menu(&ctx, &files, ("Delay", false), Action::Reset, "", draw);
        assert_eq!(shutter_of(&object.borrow()).delay, None);
        assert!(!drawn().iter().any(|(text, _)| text == "Value"), "gone with it");

        // A vector, a colour in an `Option` ticked from None, and in a struct variant
        // other than the default's: their own rows (pasted as numbers), not folded
        // structs or a dropdown of colour spaces.
        let count = |drawn: &[(String, egui::Rect)], text: &str| drawn.iter().filter(|(t, _)| t == text).count();
        let ys = count(&drawn(), "Y");
        paste("Aim", "true");
        let seen = drawn();
        assert_eq!(count(&seen, "Y"), ys + 1, "one more vector's boxes (Offset has the others): {seen:?}");
        assert_eq!(count(&seen, "Srgba"), 0);
        paste("Value", "(1.0, 2.0, 3.0)");
        assert_eq!(shutter_of(&object.borrow()).aim, Some(Vec3::new(1.0, 2.0, 3.0)));
        on_menu(&ctx, &files, ("Aim", false), Action::Reset, "", draw);
        paste("Glow", "true");
        assert!(!drawn().iter().any(|(text, _)| text == "Srgba" || text == "LinearRgba"), "a swatch, not its colour spaces");
        paste("Value", "(1.0, 0.0, 0.0, 1.0)");
        // Kept in the colour space its default is in: `Color::default()` is `Color::WHITE`, linear in Bevy 0.16.
        let glow = shutter_of(&object.borrow()).glow.expect("ticked").to_srgba().to_f32_array();
        assert!(glow.iter().zip([1.0, 0.0, 0.0, 1.0]).all(|(now, red)| (now - red).abs() < 1e-5), "{glow:?}");
        paste("Style", "Slide");
        paste("By", "(0.0, 0.5, 0.0)");
        assert_eq!(shutter_of(&object.borrow()).style, ShutterStyle::Slide { by: Vec3::new(0.0, 0.5, 0.0) });

        let open = egui::Id::new(("game component struct open", details_view::game_component_group("Shutter"), "rest"));
        ctx.data_mut(|d| d.insert_temp(open, true));
        let seen = drawn();
        assert!(left_of(&seen, "Translation") > left_of(&seen, "Rest") && seen.iter().any(|(text, _)| text == "Scale"), "{seen:?}");
        paste("Translation", "(1.0, 2.0, 3.0)");
        paste("Rotation", "(0.0, 90.0, 0.0)");
        let rest = shutter_of(&object.borrow()).rest;
        assert_eq!(rest.translation, Vec3::new(1.0, 2.0, 3.0));
        assert!(rest.rotation.abs_diff_eq(Quat::from_rotation_y(90_f32.to_radians()), 1e-5), "in degrees: {:?}", rest.rotation);
    }

    /// Every row is changed as a class field's is, by its right-click menu too: pasted
    /// and reset, written back into the level's text as the level writes it; an enum
    /// pasted by its variant's name, its fields their defaults.
    #[test]
    fn a_game_components_rows_paste_and_reset() {
        register();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(with_shutter(&Shutter::default()));
        let files = Files::default();
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let choose = |row: &str, action: Action, clipboard: &str| {
            property_menu::open_menu_of(&ctx, row);
            panel_frame_input(&ctx, "", default(), &files, draw);
            property_menu::choose_in_open_menu(&ctx, action);
            panel_frame_input(&ctx, clipboard, default(), &files, draw);
        };
        texts(&ctx, &files, draw);
        let pastes = [
            ("Open", "true"),
            ("Speed", "3.5"),
            ("Slats", "12"),
            ("Label", "\"Back door\""),
            ("Stops", "[0.25, 0.75]"),
            ("Style", "Fold"),
            ("Offset", "(1.0, 2.0, 3.0)"),
            ("Tint", "(1.0, 0.0, 0.0, 1.0)"),
        ];
        for (row, clipboard) in pastes {
            choose(row, Action::Paste, clipboard);
        }
        let pasted = Shutter {
            open: true,
            speed: 3.5,
            slats: 12,
            label: "Back door".into(),
            stops: vec![0.25, 0.75],
            style: ShutterStyle::Fold { panels: 0 },
            offset: Vec3::new(1.0, 2.0, 3.0),
            tint: Color::srgba(1.0, 0.0, 0.0, 1.0),
            ..default()
        };
        assert_eq!(shutter_of(&object.borrow()), pasted);
        assert_eq!(object.borrow().game_components["Shutter"], text_of(&pasted), "as the level writes it");
        for row in ["Speed", "Style", "Tint"] {
            choose(row, Action::Reset, "");
        }
        let reset = Shutter { speed: 2.0, style: ShutterStyle::Roll, tint: Color::srgb(1.0, 1.0, 1.0), ..pasted };
        assert_eq!(shutter_of(&object.borrow()), reset);
    }

    /// A text whose field says it names a file (`#[reflect(@AssetKind::Texture)]`) is
    /// an asset picker as a class's asset field is: its dropdown lists the files of that
    /// kind and choosing one sets it, "" being None; an `Option`'s value too, and a
    /// file pasted.
    #[test]
    fn a_game_components_asset_field_is_an_asset_picker() {
        register();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(with_shutter(&Shutter { backdrop: Some(String::new()), ..default() }));
        let files = Files { textures: vec!["Textures/wood.png".into(), "Textures/sky.png".into()], ..Files::default() };
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let find = |texts: &[(String, egui::Rect)], text: &str| texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).1.center();
        let open = |id: &str| {
            crate::asset_picker::open_picker_of(&ctx, id);
            panel_frame_input(&ctx, "", default(), &files, draw);
            panel_frame_input(&ctx, "", default(), &files, draw).2
        };
        let shown = texts(&ctx, &files, draw);
        assert!(shown.iter().any(|text| text == "Poster") && shown.iter().filter(|text| *text == "None").count() >= 2, "{shown:?}");

        let listed = open("texture poster");
        find(&listed, "2 items");
        click_in_panel(&ctx, &files, "", find(&listed, "sky.png"), draw);
        assert_eq!(shutter_of(&object.borrow()).poster, "Textures/sky.png");
        // The `Option`'s value, by its place.
        let listed = open("texture 0");
        click_in_panel(&ctx, &files, "", find(&listed, "wood.png"), draw);
        assert_eq!(shutter_of(&object.borrow()).backdrop.as_deref(), Some("Textures/wood.png"));
        on_menu(&ctx, &files, ("Poster", false), Action::Paste, "\"Textures/wood.png\"", draw);
        assert_eq!(shutter_of(&object.borrow()).poster, "Textures/wood.png");
        let shown = texts(&ctx, &files, draw);
        assert!(shown.iter().any(|text| text == "wood.png"), "the chosen file's name: {shown:?}");
    }

    /// A game's component naming other objects of the level, and files in a list and in
    /// an enum's variants.
    #[derive(Component, Reflect, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Latch {
        /// What it locks.
        locks: Option<Entity>,
        pin: Entity,
        chain: Vec<Entity>,
        #[reflect(@AssetKind::Texture)]
        posters: Vec<String>,
        #[reflect(@AssetKind::Texture)]
        sign: Sign,
    }

    impl Default for Latch {
        fn default() -> Self {
            Self { locks: None, pin: Entity::PLACEHOLDER, chain: Vec::new(), posters: Vec::new(), sign: Sign::Blank }
        }
    }

    #[derive(Reflect, Clone, Debug, PartialEq)]
    enum Sign {
        Blank,
        Painted(String),
        Lit { picture: String },
    }

    fn latch_object(latch: &Latch) -> RefCell<LevelObjectData> {
        App::new().register_game_component::<Latch>();
        let mut object = LevelObjectData::new("Gate", Transform::IDENTITY, ObjectKind::Empty);
        object.game_components.insert("Latch".into(), write_game_component(latch.as_partial_reflect()).unwrap());
        RefCell::new(object)
    }

    fn latch_of(object: &RefCell<LevelObjectData>) -> Latch {
        let read = read_game_component("Latch", &object.borrow().game_components["Latch"]).unwrap();
        read.downcast_ref::<Latch>().unwrap().clone()
    }

    fn level_object(entity: Entity, name: &str) -> (Candidate, String, Vec<&'static str>) {
        (Candidate { entity, name: name.into(), icon: icons::CUBE, colour: theme::TEXT, kind: String::new() }, String::new(), Vec::new())
    }

    /// An `Entity` field (an `Option` of one, a list of them) is an object picker as a
    /// class's object field is, by the object's name: picked with the eyedropper, pasted
    /// by name, reset to none; a name the level hasn't got shown as it is.
    #[test]
    fn a_game_components_entity_fields_are_object_pickers() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let (door, lamp) = (Entity::from_raw(7), Entity::from_raw(8));
        let object = latch_object(&Latch { pin: missing_object("Ghost"), ..default() });
        let objects = vec![level_object(door, "Door"), level_object(lamp, "Lamp")];
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let files = Files { objects: objects.clone(), ..default() };
        let shown = texts(&ctx, &files, draw);
        assert!(["Locks", "Pin", "Chain", "Ghost"].iter().all(|row| shown.iter().any(|text| text == row)), "{shown:?}");
        assert!(!shown.iter().any(|text| text == "set in code"), "{shown:?}");

        let scene = PickerScene { picked: Some(("class.locks".into(), door)), ..default() };
        panel_frame_input(&ctx, "", default(), &Files { objects: objects.clone(), scene, ..default() }, draw);
        assert_eq!(latch_of(&object).locks, Some(door), "picked with the eyedropper");
        on_menu(&ctx, &files, ("Pin", false), Action::Paste, "\"Lamp\"", draw);
        // As an array of objects copies: each an `Option` of a name.
        on_menu(&ctx, &files, ("Chain", false), Action::Paste, "[Some(\"Lamp\"), Some(\"Door\")]", draw);
        assert_eq!(latch_of(&object), Latch { locks: Some(door), pin: lamp, chain: vec![lamp, door], ..default() });
        let shown = texts(&ctx, &files, draw);
        assert!(shown.iter().filter(|text| *text == "Lamp").count() >= 2, "shown by name: {shown:?}");
        on_menu(&ctx, &files, ("Locks", false), Action::Reset, "", draw);
        assert_eq!(latch_of(&object).locks, None);
    }

    /// An asset kind on a list of texts makes each item an asset picker, and on an enum
    /// its variants' texts, as Where It's Used finds their files (`for_each_asset_path`).
    #[test]
    fn an_asset_kind_reaches_a_lists_items_and_an_enums_variants() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let files = Files { textures: vec!["Textures/wood.png".into(), "Textures/sky.png".into(), "Textures/moon.png".into()], ..Files::default() };
        let latch = Latch { posters: vec!["Textures/wood.png".into(), "Textures/sky.png".into()], sign: Sign::Lit { picture: "Textures/moon.png".into() }, ..default() };
        let object = latch_object(&latch);
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let shown = texts(&ctx, &files, draw);
        for file in ["wood.png", "sky.png", "moon.png"] {
            assert!(shown.iter().any(|text| text == file), "{file} in a picker: {shown:?}");
        }
        object.borrow_mut().game_components.insert("Latch".into(), write_game_component(&Latch { sign: Sign::Painted("Textures/sky.png".into()), ..default() }).unwrap());
        let shown = texts(&ctx, &files, draw);
        assert!(shown.iter().any(|text| text == "sky.png"), "a tuple variant's too: {shown:?}");
    }

    /// A game's component with a list of structs.
    #[derive(Component, Reflect, Clone, Debug, PartialEq, Default)]
    #[reflect(Component, Default)]
    struct Track {
        /// Where it stops on its way.
        stops: Vec<Stop>,
    }

    #[derive(Reflect, Clone, Debug, PartialEq)]
    #[reflect(Default)]
    struct Stop {
        at: Vec3,
        #[reflect(@Unit::Seconds)]
        wait: f32,
        #[reflect(@AssetKind::Texture)]
        sign: String,
        by: Option<Entity>,
    }

    impl Default for Stop {
        fn default() -> Self {
            Self { at: Vec3::ZERO, wait: 1.0, sign: String::new(), by: None }
        }
    }

    /// A stop `wait`s long at `x`.
    fn stop_at(x: f32, wait: f32) -> Stop {
        Stop { at: Vec3::new(x, 0.0, 0.0), wait, ..default() }
    }

    /// Properties showing an object with one game component, `name`.
    struct TrackPanel {
        ctx: egui::Context,
        object: RefCell<LevelObjectData>,
        files: Files<'static>,
        name: &'static str,
    }

    impl TrackPanel {
        fn new(track: &Track, files: Files<'static>) -> Self {
            Self::with(track, files)
        }

        /// An object with `value`, the game's component of its type's name.
        fn with<T: Component<Mutability = bevy::ecs::component::Mutable> + Reflect + FromReflect + bevy::reflect::GetTypeRegistration + bevy::reflect::Typed + Default>(value: &T, files: Files<'static>) -> Self {
            Self::with_app(App::new(), value, files)
        }

        /// [`Self::with`] in `app`, which has the types only its maps hold registered, as
        /// a game's has.
        fn with_app<T: Component<Mutability = bevy::ecs::component::Mutable> + Reflect + FromReflect + bevy::reflect::GetTypeRegistration + bevy::reflect::Typed + Default>(
            mut app: App,
            value: &T,
            files: Files<'static>,
        ) -> Self {
            app.register_game_component::<T>();
            let ctx = egui::Context::default();
            ctx.set_fonts(theme::fonts());
            let name = T::type_info().type_path_table().short_path();
            let mut object = LevelObjectData::new("Tram", Transform::IDENTITY, ObjectKind::Empty);
            object.game_components.insert(name.into(), write_game_component(value.as_partial_reflect()).unwrap());
            // The app's types, as the editor's: an item's default.
            let files = Files { game_types: app.world().resource::<AppTypeRegistry>().clone(), ..files };
            Self { ctx, object: RefCell::new(object), files, name }
        }

        /// Its component as it is now.
        fn value<T: Reflect + Clone>(&self) -> T {
            let read = read_game_component(self.name, &self.object.borrow().game_components[self.name]).unwrap();
            read.downcast_ref::<T>().unwrap().clone()
        }

        fn draw(&self) -> impl Fn(&mut Panel, &mut Commands) + '_ {
            |panel, commands| panel.game_components(&mut self.object.borrow_mut(), Entity::PLACEHOLDER, commands)
        }

        fn drawn(&self) -> Vec<(String, egui::Rect)> {
            panel_frame_input(&self.ctx, "", default(), &self.files, self.draw());
            panel_frame_input(&self.ctx, "", default(), &self.files, self.draw()).2
        }

        /// Whose rows they are, in their ids.
        fn of(&self) -> egui::Id {
            egui::Id::new(Entity::PLACEHOLDER).with(("game component", self.name))
        }

        fn track(&self) -> Track {
            self.value()
        }

        fn click(&self, text: &str) {
            let drawn = self.drawn();
            let at = drawn.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {drawn:?}")).1.center();
            click_in_panel(&self.ctx, &self.files, "", at, self.draw());
        }

        fn menu(&self, row: &str, action: Action, clipboard: &str) -> (Vec<String>, Option<String>) {
            on_menu(&self.ctx, &self.files, (row, false), action, clipboard, self.draw())
        }

        /// Chooses `entry` in the dropdown of item `index`.
        fn item_menu(&self, index: usize, entry: &str) {
            self.item_menu_of("class.stops", index, entry);
        }

        /// Chooses `entry` in the dropdown of item `index` of the array `array`.
        fn item_menu_of(&self, array: &str, index: usize, entry: &str) {
            self.drawn();
            array_field::open_element_menu_of(&self.ctx, array, index);
            self.click(entry);
        }

        /// Folds or unfolds the list of the field `key`, as its arrow does.
        fn unfold(&self, key: &str, open: bool) {
            self.ctx.data_mut(|d| d.insert_temp(egui::Id::new(("details array open", format!("class.{key}").as_str())), open));
        }
    }

    /// A list of structs is an array as a class's: + adds an item of its type's
    /// default, each item `[0]`, `[1]`... folded with its fields' rows indented under it
    /// once unfolded (a vector, a number with its unit, an asset picker, an object
    /// picker), changed as any row; its dropdown inserts, duplicates and deletes one;
    /// the bin empties it.
    #[test]
    fn a_list_of_structs_is_an_array_of_folded_items() {
        let panel = TrackPanel::new(&Track::default(), Files::default());
        let seen = panel.drawn();
        assert!(seen.iter().any(|(text, _)| text == "Stops") && seen.iter().any(|(text, _)| text == "0 items"), "{seen:?}");
        assert!(!seen.iter().any(|(text, _)| text == "set in code"), "{seen:?}");
        let words = search_words("Track", &panel.object.borrow().game_components["Track"]);
        assert!(words.contains("wait") && words.contains("sign"), "found by its items' fields while it has none: {words}");
        let at = panel.ctx.read_response(array_field::array_id("class.stops", panel.of()).with("add")).expect("its +").rect.center();
        click_in_panel(&panel.ctx, &panel.files, "", at, panel.draw());
        assert_eq!(panel.track().stops, [Stop::default()], "its type's default");

        let seen = panel.drawn();
        assert!(seen.iter().any(|(text, _)| text == "[0]") && seen.iter().any(|(text, _)| text == "4 fields"), "{seen:?}");
        assert!(!seen.iter().any(|(text, _)| text == "Wait"), "folded: {seen:?}");
        panel.ctx.data_mut(|d| d.insert_temp(array_field::element_open_id("class.stops", 0), true));
        let seen = panel.drawn();
        let left_of = |text: &str| seen.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {seen:?}")).1.left();
        assert!((left_of("At") - left_of("[0]")).abs() < 2.0 && left_of("Wait") == left_of("At"), "under its name: {seen:?}");
        assert!(seen.iter().any(|(text, _)| text == "1.0 s") && seen.iter().any(|(text, _)| text == "Sign") && seen.iter().any(|(text, _)| text == "By"), "{seen:?}");

        panel.menu("Wait", Action::Paste, "2.5");
        panel.menu("At", Action::Paste, "(1.0, 0.0, 0.0)");
        assert_eq!(panel.track().stops, [stop_at(1.0, 2.5)]);
        panel.item_menu(0, "Duplicate");
        assert_eq!(panel.track().stops, [stop_at(1.0, 2.5), stop_at(1.0, 2.5)]);
        panel.item_menu(0, "Insert");
        assert_eq!(panel.track().stops, [Stop::default(), stop_at(1.0, 2.5), stop_at(1.0, 2.5)]);
        // The first item's rows are its own: the second's unchanged.
        panel.menu("Wait", Action::Reset, "");
        panel.menu("Wait", Action::Paste, "3.0");
        assert_eq!(panel.track().stops, [Stop { wait: 3.0, ..default() }, stop_at(1.0, 2.5), stop_at(1.0, 2.5)]);
        panel.item_menu(1, "Delete");
        assert_eq!(panel.track().stops, [Stop { wait: 3.0, ..default() }, stop_at(1.0, 2.5)]);
        let at = panel.ctx.read_response(array_field::array_id("class.stops", panel.of()).with("empty")).expect("its bin").rect.center();
        click_in_panel(&panel.ctx, &panel.files, "", at, panel.draw());
        assert!(panel.track().stops.is_empty());
    }

    /// An item is copied and pasted as the level writes it, the whole list too (also
    /// shorter); its fields' rows aren't lines of the section's Copy All, the list is;
    /// Reset to Default and the others selected make it as long as it's set.
    #[test]
    fn a_list_of_structs_copies_pastes_and_resets_whole() {
        let panel = TrackPanel::new(&Track { stops: vec![stop_at(1.0, 2.0), stop_at(2.0, 3.0)] }, Files::default());
        panel.drawn();
        let (copied, _) = panel.menu("[1]", Action::Copy, "");
        let item = copied.first().cloned().expect("copied");
        assert!(item.starts_with("(at:") && item.contains("wait:3.0"), "as the level writes it: {item}");
        panel.menu("[0]", Action::Paste, &item);
        assert_eq!(panel.track().stops, [stop_at(2.0, 3.0), stop_at(2.0, 3.0)]);
        let (_, failed) = panel.menu("[0]", Action::Paste, "(colour: Red)");
        assert!(failed.is_some() && panel.track().stops[0] == stop_at(2.0, 3.0), "not one: {failed:?}");

        let (copied, _) = panel.menu("Stops", Action::Copy, "");
        let whole = copied.first().cloned().expect("copied");
        assert_eq!(whole, format!("[{item},{item}]"));
        panel.menu("Stops", Action::Paste, &format!("[{item}]"));
        assert_eq!(panel.track().stops, [stop_at(2.0, 3.0)], "shorter");
        panel.menu("Stops", Action::Paste, &whole);
        assert_eq!(panel.track().stops.len(), 2);
        panel.ctx.data_mut(|d| d.insert_temp(array_field::element_open_id("class.stops", 0), true));
        property_menu::open_section_menu_of(&panel.ctx, "Track");
        panel.drawn();
        property_menu::choose_in_open_menu(&panel.ctx, Action::CopyAll);
        let all = panel_frame_input(&panel.ctx, "", default(), &panel.files, panel.draw()).0.first().cloned().unwrap_or_default();
        assert!(all.contains(&format!("Stops={whole}")) && !all.contains("Wait="), "{all}");
        panel.menu("Stops", Action::Reset, "");
        assert!(panel.track().stops.is_empty(), "its default");

        // The others selected: as short as it's made.
        let (long, short) = (Track { stops: vec![stop_at(1.0, 1.0), stop_at(2.0, 2.0)] }, Track { stops: vec![stop_at(1.0, 1.0)] });
        let text = |track: &Track| BTreeMap::from([("Track".to_owned(), write_game_component(track.as_partial_reflect()).unwrap())]);
        let mut other = text(&long);
        copy_changes(&mut other, &text(&long), &text(&short));
        assert_eq!(other, text(&short));
    }

    /// The section's menu takes the component off the object; one this program doesn't
    /// have is shown with a note and kept as it was written.
    #[test]
    fn a_game_component_is_removed_by_its_sections_menu_and_an_unknown_one_kept() {
        register();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut window = with_shutter(&Shutter::default());
        window.game_components.insert("NotInThisGame".into(), "(speed: Fast)".into());
        let object = RefCell::new(window);
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let shown = texts(&ctx, &Files::default(), draw);
        assert!(shown.iter().any(|text| text == "NOTINTHISGAME"), "section titles are shown in capitals: {shown:?}");
        assert!(shown.iter().any(|text| text.starts_with("This program doesn't have this component")), "{shown:?}");
        on_section(&ctx, "Shutter", Action::Remove, "", draw);
        let left: Vec<String> = object.borrow().game_components.keys().cloned().collect();
        assert_eq!(left, ["NotInThisGame"]);
        assert_eq!(object.borrow().game_components["NotInThisGame"], "(speed: Fast)");
    }

    /// Others selected get only what changed: the field edited (theirs kept otherwise),
    /// a component added where they haven't it, one taken off.
    #[test]
    fn the_others_selected_get_only_the_fields_changed() {
        register();
        let before = with_shutter(&Shutter::default()).game_components;
        let after = with_shutter(&Shutter { speed: 3.5, ..default() }).game_components;
        let mut other = with_shutter(&Shutter { label: "Other".into(), ..default() }).game_components;
        copy_changes(&mut other, &before, &after);
        let other = LevelObjectData { game_components: other, ..LevelObjectData::new("Other", Transform::IDENTITY, ObjectKind::Empty) };
        assert_eq!(shutter_of(&other), Shutter { speed: 3.5, label: "Other".into(), ..default() });

        let mut bare = BTreeMap::new();
        copy_changes(&mut bare, &BTreeMap::new(), &after);
        assert_eq!(bare, after, "added");
        copy_changes(&mut bare, &after, &BTreeMap::new());
        assert!(bare.is_empty(), "taken off");

        // A list made shorter: as short on the others.
        let long = Shutter { stops: vec![0.25, 0.75], ..default() };
        let (before, after) = (with_shutter(&long).game_components, with_shutter(&Shutter { stops: vec![0.25], ..default() }).game_components);
        let mut other = with_shutter(&Shutter { label: "Other".into(), ..long.clone() }).game_components;
        copy_changes(&mut other, &before, &after);
        let other = LevelObjectData { game_components: other, ..LevelObjectData::new("Other", Transform::IDENTITY, ObjectKind::Empty) };
        assert_eq!(shutter_of(&other), Shutter { label: "Other".into(), stops: vec![0.25], ..default() });
    }

    /// An item deleted from a list's row (its dropdown's Delete) is gone from the
    /// component, also where the list is then shorter than its default's.
    #[test]
    fn an_item_deleted_from_a_list_row_is_gone() {
        register();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(with_shutter(&Shutter { stops: vec![0.25, 0.75], ..default() }));
        let files = Files::default();
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        for left in [vec![0.75], vec![]] {
            texts(&ctx, &files, draw);
            array_field::open_element_menu_of(&ctx, "class.stops", 0);
            // The first frame measures the dropdown.
            panel_frame_input(&ctx, "", default(), &files, draw);
            let drawn = panel_frame_input(&ctx, "", default(), &files, draw).2;
            let delete = drawn.iter().find(|(text, _)| text == "Delete").expect("its dropdown open").1.center();
            click_in_panel(&ctx, &files, "", delete, draw);
            assert_eq!(shutter_of(&object.borrow()).stops, left);
        }
    }

    /// A game's component with lists whose items are shown whole on their rows.
    #[derive(Component, Reflect, Clone, Debug, PartialEq, Default)]
    #[reflect(Component, Default)]
    struct Lantern {
        /// Where it hangs on its way.
        #[reflect(@Unit::Metres, @-5.0..=5.0)]
        points: Vec<Vec3>,
        sizes: Vec<Vec2>,
        turns: Vec<Quat>,
        tints: Vec<Color>,
        glows: Vec<LinearRgba>,
        /// How it's covered at each point.
        #[reflect(@AssetKind::Texture)]
        covers: Vec<Cover>,
        /// A list of `Option`s: a tick each.
        maybe: Vec<Option<f32>>,
    }

    /// Without a default: an item added is its first variant.
    #[derive(Reflect, Clone, Debug, PartialEq)]
    enum Cover {
        Open,
        Panels { count: u32 },
        Painted(String),
    }

    fn some_lantern() -> Lantern {
        Lantern {
            points: vec![Vec3::new(1.0, 2.0, 3.0)],
            sizes: vec![Vec2::ONE],
            turns: vec![Quat::from_rotation_y(90_f32.to_radians())],
            tints: vec![Color::srgb(1.0, 0.0, 0.0)],
            glows: vec![LinearRgba::BLUE],
            covers: vec![Cover::Open, Cover::Panels { count: 3 }, Cover::Painted("Textures/sky.png".into())],
            maybe: Vec::new(),
        }
    }

    /// A list of vectors, rotations, colours or enums is an array as a class's, each
    /// item whole on its row: X, Y and Z boxes, a swatch (not its colour spaces), an
    /// enum's dropdown with the chosen variant's fields' rows under it, an asset kind
    /// reaching them.
    #[test]
    fn a_list_of_vectors_colours_or_enums_shows_each_item_whole() {
        let lantern = some_lantern();
        let panel = TrackPanel::with(&lantern, Files { textures: vec!["Textures/sky.png".into()], ..Files::default() });
        let seen = panel.drawn();
        let count = |text: &str| seen.iter().filter(|(t, _)| t == text).count();
        for row in ["Points", "Sizes", "Turns", "Tints", "Glows", "Covers", "Maybe", "1 item", "3 items", "[0]", "[2]", "Open", "Panels", "Painted", "Count", "Value", "sky.png"] {
            assert!(count(row) > 0, "{row} in {seen:?}");
        }
        assert_eq!((count("X"), count("Y"), count("Z")), (3, 3, 2), "boxes of two vectors, a rotation and a size: {seen:?}");
        assert_eq!(count("set in code"), 0, "{seen:?}");
        assert_eq!(count("Value"), 1, "Painted's, not a colour's: {seen:?}");
        for none in ["Srgba", "LinearRgba", "Red", "W", "3 fields"] {
            assert_eq!(count(none), 0, "{none} not shown: {seen:?}");
        }
        let left_of = |text: &str| seen.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {seen:?}")).1.left();
        assert!((left_of("Count") - left_of("[1]")).abs() < 5.0 && left_of("Count") > left_of("Covers"), "under its item's name: {seen:?}");
        assert_eq!(panel.value::<Lantern>(), lantern, "nothing changed by showing it");
        let words = search_words("Lantern", &panel.object.borrow().game_components["Lantern"]);
        assert!(words.contains("count") && !words.contains("red"), "found by its enums' variants' fields, not a colour's: {words}");
        let mut visited = Vec::new();
        let mut value = lantern.clone();
        nos_engine::game_state::for_each_asset_path(value.as_partial_reflect_mut(), |kind, _, path| visited.push((kind, path.clone())));
        assert_eq!(visited, [(AssetKind::Texture, "Textures/sky.png".to_owned())], "as Where It's Used finds it");
    }

    /// Whole items are added (their type's default, an enum without one its first
    /// variant), pasted and copied as their rows' numbers (a rotation in degrees, a
    /// colour in sRGB), an enum by its variant or as the level writes it; the whole list
    /// longer and shorter; an enum item's variant chosen in its dropdown, its fields'
    /// rows its own; the others selected as short as it's made.
    #[test]
    fn whole_items_are_added_pasted_and_copied() {
        let panel = TrackPanel::with(&Lantern::default(), Files::default());
        panel.drawn();
        for key in ["points", "turns", "tints", "covers"] {
            panel.drawn();
            let at = panel.ctx.read_response(array_field::array_id(&format!("class.{key}"), panel.of()).with("add")).expect("its +").rect.center();
            click_in_panel(&panel.ctx, &panel.files, "", at, panel.draw());
        }
        let lantern = panel.value::<Lantern>();
        assert_eq!((lantern.points, lantern.turns, lantern.covers), (vec![Vec3::ZERO], vec![Quat::IDENTITY], vec![Cover::Open]));
        assert_eq!(lantern.tints, [Color::default()]);

        // Only the list looked at open: its items are the first "[0]".
        let only = |key: &str| {
            for each in ["points", "turns", "tints", "covers"] {
                panel.unfold(each, each == key);
            }
        };
        only("points");
        panel.menu("[0]", Action::Paste, "(1.0, 2.0, 3.0)");
        assert_eq!(panel.value::<Lantern>().points, [Vec3::new(1.0, 2.0, 3.0)]);
        assert_eq!(panel.menu("[0]", Action::Copy, "").0, ["(1.0,2.0,3.0)"], "as a Location copies");
        assert_eq!(panel.menu("Points", Action::Copy, "").0, ["[(1.0,2.0,3.0)]"]);
        panel.menu("Points", Action::Paste, "[(0.5, 0.0, 0.0), (0.0, 0.5, 0.0), (9.0, 0.0, 0.0)]");
        assert_eq!(panel.value::<Lantern>().points, [Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.0, 0.5, 0.0), Vec3::new(5.0, 0.0, 0.0)], "longer, within its limits");
        panel.menu("Points", Action::Paste, "[(0.5, 0.0, 0.0)]");
        assert_eq!(panel.value::<Lantern>().points, [Vec3::new(0.5, 0.0, 0.0)], "shorter");
        let (_, failed) = panel.menu("[0]", Action::Paste, "(1.0, 2.0)");
        assert!(failed.is_some() && panel.value::<Lantern>().points == [Vec3::new(0.5, 0.0, 0.0)], "not three numbers: {failed:?}");

        only("turns");
        panel.menu("[0]", Action::Paste, "(0.0, 90.0, 0.0)");
        assert!(panel.value::<Lantern>().turns[0].abs_diff_eq(Quat::from_rotation_y(90_f32.to_radians()), 1e-5), "in degrees");
        assert_eq!(panel.menu("[0]", Action::Copy, "").0, ["(0.0,90.0,0.0)"]);

        only("tints");
        panel.menu("[0]", Action::Paste, "(1.0, 0.0, 0.0, 1.0)");
        let red = panel.value::<Lantern>().tints[0].to_srgba().to_f32_array();
        assert!(red.iter().zip([1.0, 0.0, 0.0, 1.0]).all(|(now, was)| (now - was).abs() < 1e-5), "{red:?}");
        // In sRGB, as a colour's row copies it (its default is linear: 0.99999994 for 1).
        let copied = read_number_lists(&panel.menu("Tints", Action::Copy, "").0[0], 4).expect("a list of four numbers each");
        assert!(copied.len() == 1 && copied[0].iter().zip([1.0, 0.0, 0.0, 1.0]).all(|(now, was)| (now - was).abs() < 1e-5), "{copied:?}");

        only("covers");
        panel.menu("[0]", Action::Paste, "Panels");
        assert_eq!(panel.value::<Lantern>().covers, [Cover::Panels { count: 0 }], "by its variant's name");
        panel.menu("Count", Action::Paste, "4");
        assert_eq!(panel.menu("[0]", Action::Copy, "").0, ["Panels(count:4)"], "as the level writes it");
        panel.item_menu_of("class.covers", 0, "Duplicate");
        panel.menu("[0]", Action::Paste, "Painted(\"Textures/sky.png\")");
        assert_eq!(panel.value::<Lantern>().covers, [Cover::Painted("Textures/sky.png".into()), Cover::Panels { count: 4 }]);
        // Its dropdown: the second item made Open, the first left as it is.
        panel.click("Panels");
        panel.click("Open");
        assert_eq!(panel.value::<Lantern>().covers, [Cover::Painted("Textures/sky.png".into()), Cover::Open]);
        panel.menu("Covers", Action::Reset, "");
        assert!(panel.value::<Lantern>().covers.is_empty(), "its default");

        // The others selected: as short as it's made.
        let (long, short) = (some_lantern(), Lantern { covers: vec![Cover::Open], ..some_lantern() });
        let text = |lantern: &Lantern| BTreeMap::from([("Lantern".to_owned(), write_game_component(lantern.as_partial_reflect()).unwrap())]);
        let mut other = text(&Lantern { points: Vec::new(), ..long.clone() });
        copy_changes(&mut other, &text(&long), &text(&short));
        assert_eq!(other, text(&Lantern { points: Vec::new(), ..short }));
    }

    /// A game's component with maps and lists of `Option`s.
    #[derive(Component, Reflect, Clone, Debug, PartialEq, Default)]
    #[reflect(Component, Default)]
    struct Pantry {
        /// How much of each there is.
        #[reflect(@Unit::Kilograms, @0.0..=10.0)]
        weights: BTreeMap<String, f32>,
        /// A `HashMap`: shown in its keys' order too.
        shelves: std::collections::HashMap<u8, Vec3>,
        #[reflect(@AssetKind::Texture)]
        moods: BTreeMap<Mood, Cover>,
        stops: BTreeMap<String, Stop>,
        lamps: BTreeMap<String, Option<Entity>>,
        open: BTreeMap<bool, bool>,
        /// Not one Properties has rows for yet: its values are lists.
        lists: BTreeMap<String, Vec<f32>>,
        /// How long each is held.
        #[reflect(@Unit::Seconds, @0.0..=5.0)]
        holds: Vec<Option<f32>>,
        who: Vec<Option<Entity>>,
    }

    #[derive(Reflect, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
    #[reflect(Default)]
    enum Mood {
        #[default]
        Calm,
        Dark,
        Alarm,
    }

    /// Properties showing an object with `pantry`.
    fn pantry_panel(pantry: &Pantry, files: Files<'static>) -> TrackPanel {
        let mut app = App::new();
        app.register_type::<Mood>().register_type::<Cover>().register_type::<Stop>().register_type::<Vec3>().register_type::<Vec<f32>>();
        TrackPanel::with_app(app, pantry, files)
    }

    fn some_pantry() -> Pantry {
        Pantry {
            weights: BTreeMap::from([("Salt".into(), 0.5), ("Flour".into(), 2.5)]),
            shelves: [(1, Vec3::Y)].into(),
            moods: BTreeMap::from([(Mood::Calm, Cover::Open), (Mood::Alarm, Cover::Painted("Textures/sky.png".into()))]),
            stops: BTreeMap::from([("Bus".into(), stop_at(1.0, 2.0))]),
            lamps: BTreeMap::from([("Hall".into(), None)]),
            open: BTreeMap::from([(true, false)]),
            lists: BTreeMap::from([("A".into(), vec![1.0])]),
            holds: vec![None, Some(2.0)],
            who: Vec::new(),
        }
    }

    /// A map is a row per entry, as Unreal's `TMap`: its key in the name column (a text
    /// box, a number, a tick, an enum's dropdown), its value beside it (a number with its
    /// unit, X / Y / Z, an enum's dropdown with its variant's fields under it, an object
    /// picker), a struct folded with its fields' rows under it once unfolded; in its keys'
    /// order. A map of lists is still set in code.
    #[test]
    fn a_map_is_a_row_per_entry_with_its_key_and_value() {
        let pantry = some_pantry();
        let panel = pantry_panel(&pantry, Files { textures: vec!["Textures/sky.png".into()], ..Files::default() });
        let seen = panel.drawn();
        let count = |text: &str| seen.iter().filter(|(t, _)| t == text).count();
        for row in ["Weights", "2 entries", "Flour", "Salt", "2.5 kg", "0.5 kg", "Shelves", "1", "Moods", "Calm", "Open", "Alarm", "Painted", "sky.png", "Stops", "Bus", "4 fields", "Lamps", "Hall", "Open", "Lists"] {
            assert!(count(row) > 0, "{row} in {seen:?}");
        }
        assert_eq!(count("set in code"), 1, "only Lists: {seen:?}");
        assert_eq!(count("Wait"), 0, "a struct folded: {seen:?}");
        let top = |text: &str| seen.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {seen:?}")).1.top();
        assert!(top("Flour") < top("Salt"), "in its keys' order: {seen:?}");
        assert!((top("Flour") - top("2.5 kg")).abs() < 4.0, "its value beside its key: {seen:?}");
        assert_eq!(panel.value::<Pantry>(), pantry, "nothing changed by showing it");
        let words = search_words("Pantry", &panel.object.borrow().game_components["Pantry"]);
        assert!(words.contains("wait") && words.contains("count"), "found by its values' fields: {words}");

        panel.ctx.data_mut(|d| d.insert_temp(array_field::element_open_id("class.stops", 0), true));
        let seen = panel.drawn();
        let left_of = |text: &str| seen.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {seen:?}")).1.left();
        assert!(seen.iter().any(|(text, _)| text == "2.0 s") && left_of("Wait") > left_of("Stops"), "unfolded, under it: {seen:?}");
    }

    /// + adds an entry under the default key, refused with a message while one has it;
    /// Duplicate a copy under the next free key (a text's "Flour 2", a number's next, an
    /// enum's next variant), refused where none is free; Delete and the bin take them
    /// away; an entry's value pasted and reset under its own key; the whole map copied and
    /// pasted as the level writes it, shorter too; Reset to Default; the others selected
    /// get it whole.
    #[test]
    fn map_entries_are_added_duplicated_pasted_and_a_used_key_refused() {
        let panel = pantry_panel(&Pantry::default(), Files::default());
        panel.drawn();
        let plus = |key: &str| {
            panel.drawn();
            let at = panel.ctx.read_response(array_field::array_id(&format!("class.{key}"), panel.of()).with("add")).expect("its +").rect.center();
            click_in_panel(&panel.ctx, &panel.files, "", at, panel.draw()).1
        };
        assert_eq!(plus("weights"), None);
        assert_eq!(panel.value::<Pantry>().weights, BTreeMap::from([(String::new(), 0.0)]));
        let refused = plus("weights");
        assert!(refused.as_ref().is_some_and(|why| why.contains("Weights") && why.contains("\"\"")), "{refused:?}");
        assert_eq!(panel.value::<Pantry>().weights.len(), 1);

        panel.menu("Weights", Action::Paste, r#"{"Flour":2.5,"Salt":0.5}"#);
        assert_eq!(panel.value::<Pantry>().weights, BTreeMap::from([("Flour".into(), 2.5), ("Salt".into(), 0.5)]), "the key it had gone");
        assert_eq!(panel.menu("Weights", Action::Copy, "").0, [r#"{"Flour":2.5,"Salt":0.5}"#]);
        assert_eq!(panel.menu("Flour", Action::Copy, "").0, ["2.5"], "an entry's value");
        panel.item_menu_of("class.weights", 0, "Duplicate");
        panel.menu("Flour 2", Action::Paste, "4.0");
        assert_eq!(panel.value::<Pantry>().weights, BTreeMap::from([("Flour".into(), 2.5), ("Flour 2".into(), 4.0), ("Salt".into(), 0.5)]));
        panel.menu("Flour 2", Action::Reset, "");
        assert_eq!(panel.value::<Pantry>().weights["Flour 2"], 0.0, "its value's default, its key kept");
        panel.item_menu_of("class.weights", 2, "Delete");
        assert_eq!(panel.value::<Pantry>().weights.keys().collect::<Vec<_>>(), ["Flour", "Flour 2"]);
        panel.menu("Weights", Action::Paste, r#"{"Salt":20.0}"#);
        assert_eq!(panel.value::<Pantry>().weights, BTreeMap::from([("Salt".into(), 20.0)]), "shorter");

        // A number's next key, an enum's next variant, a bool's other, then none free.
        assert_eq!(plus("shelves"), None);
        panel.item_menu_of("class.shelves", 0, "Duplicate");
        assert_eq!(panel.value::<Pantry>().shelves.keys().copied().collect::<BTreeSet<_>>(), BTreeSet::from([0, 1]));
        assert_eq!(plus("moods"), None);
        panel.item_menu_of("class.moods", 0, "Duplicate");
        assert_eq!(panel.value::<Pantry>().moods, BTreeMap::from([(Mood::Calm, Cover::Open), (Mood::Dark, Cover::Open)]));
        assert_eq!(plus("open"), None);
        panel.item_menu_of("class.open", 0, "Duplicate");
        assert_eq!(panel.value::<Pantry>().open, BTreeMap::from([(false, false), (true, false)]));
        panel.drawn();
        array_field::open_element_menu_of(&panel.ctx, "class.open", 0);
        panel.drawn();
        let at = panel.drawn().iter().filter(|(text, _)| text == "Duplicate").last().expect("its dropdown").1.center();
        let refused = click_in_panel(&panel.ctx, &panel.files, "", at, panel.draw()).1;
        assert!(refused.is_some() && panel.value::<Pantry>().open.len() == 2, "no free key: {refused:?}");

        let at = panel.ctx.read_response(array_field::array_id("class.shelves", panel.of()).with("empty")).expect("its bin").rect.center();
        click_in_panel(&panel.ctx, &panel.files, "", at, panel.draw());
        assert!(panel.value::<Pantry>().shelves.is_empty());
        panel.menu("Moods", Action::Reset, "");
        assert!(panel.value::<Pantry>().moods.is_empty(), "its default");

        // The others selected: the map as it's made, without the keys taken away.
        let (long, short) = (some_pantry(), Pantry { weights: BTreeMap::from([("Salt".into(), 0.5)]), ..some_pantry() });
        let text = |pantry: &Pantry| BTreeMap::from([("Pantry".to_owned(), write_game_component(pantry.as_partial_reflect()).unwrap())]);
        let mut other = text(&Pantry { holds: Vec::new(), ..long.clone() });
        copy_changes(&mut other, &text(&long), &text(&short));
        assert_eq!(other, text(&Pantry { holds: Vec::new(), ..short }));
    }

    /// A list of `Option`s is an array of ticks, each ticked item's value a row under it
    /// with the field's unit; + adds none; a tick makes it its value's default; pasted as
    /// the level writes it. A list of `Option`s of objects is a class's array of objects,
    /// "" for none.
    #[test]
    fn a_list_of_options_is_ticks_with_their_values() {
        let gate = Entity::from_raw(7);
        let panel = pantry_panel(&Pantry { holds: vec![None, Some(2.0)], ..default() }, Files { objects: vec![level_object(gate, "Gate")], ..Files::default() });
        let seen = panel.drawn();
        let count = |text: &str| seen.iter().filter(|(t, _)| t == text).count();
        for row in ["Holds", "2 items", "[0]", "[1]", "Value", "2.0 s", "Who"] {
            assert!(count(row) > 0, "{row} in {seen:?}");
        }
        assert_eq!(count("Value"), 1, "only the ticked one's: {seen:?}");
        let at = |text: &str| seen.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {seen:?}")).1;
        assert!((at("Value").left() - at("[1]").left()).abs() < 5.0 && at("Value").top() > at("[1]").top(), "under its item's name: {seen:?}");

        // Its tick: where its value's column starts, on the item's row.
        let tick = egui::pos2(at("2 items").left() + 8.0, at("[0]").center().y);
        click_in_panel(&panel.ctx, &panel.files, "", tick, panel.draw());
        assert_eq!(panel.value::<Pantry>().holds, [Some(0.0), Some(2.0)], "ticked: its value's default");
        panel.menu("[0]", Action::Paste, "None");
        panel.menu("[1]", Action::Paste, "Some(1.5)");
        assert_eq!(panel.value::<Pantry>().holds, [None, Some(1.5)]);
        assert_eq!(panel.menu("Holds", Action::Copy, "").0, ["[None,Some(1.5)]"]);
        let at = panel.ctx.read_response(array_field::array_id("class.holds", panel.of()).with("add")).expect("its +").rect.center();
        click_in_panel(&panel.ctx, &panel.files, "", at, panel.draw());
        assert_eq!(panel.value::<Pantry>().holds, [None, Some(1.5), None], "+ adds none");

        panel.menu("Who", Action::Paste, r#"[Some("Gate"), None]"#);
        assert_eq!(panel.value::<Pantry>().who, [Some(gate), None], "objects by name, as a class's array copies them");
        let value = panel.value::<Pantry>();
        let (list, _) = field_list(value.as_partial_reflect(), value.as_partial_reflect(), &Said::default(), Names(&[]));
        assert_eq!(list.arrays.get("who"), Some(&FieldKind::Object), "a class's array of objects");
    }

    /// A game's component naming data assets and objects with a component.
    #[derive(Component, Reflect, Clone, Debug, Default, PartialEq)]
    #[reflect(Component, Default)]
    struct Bolt {
        /// What opens it.
        #[reflect(@DataOf("Item"))]
        key: String,
        #[reflect(@DataOf("Item"))]
        spares: Vec<String>,
        #[reflect(@DataOf("Item"))]
        spare: Option<String>,
        /// The other bolt of a pair.
        #[reflect(@OnlyWith("Bolt"))]
        pair: Option<Entity>,
        #[reflect(@OnlyWith("Bolt"))]
        chain: Vec<Entity>,
    }

    /// A text with `@DataOf("Item")` (a list of them, an `Option`'s value) is a class's
    /// data field: a picker of the data files of that kind only; an `Entity` field with
    /// `@OnlyWith("Bolt")` an object picker of the objects with a Bolt only, as a class's
    /// `ObjectRef<Door>` takes only doors: the eyedropper and Paste refuse the others.
    #[test]
    fn data_fields_and_fields_taking_only_objects_with_a_component() {
        App::new().register_game_component::<Bolt>();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let (gate, lamp) = (Entity::from_raw(7), Entity::from_raw(8));
        let mut object = LevelObjectData::new("Gate", Transform::IDENTITY, ObjectKind::Empty);
        object.game_components.insert("Bolt".into(), write_game_component(Bolt::default().as_partial_reflect()).unwrap());
        let object = RefCell::new(object);
        let bolt_of = || read_game_component("Bolt", &object.borrow().game_components["Bolt"]).unwrap().downcast_ref::<Bolt>().unwrap().clone();

        // As a class's `DataRef` and `ObjectRef<Bolt>`.
        let value = Bolt::default();
        let (list, _) = field_list(value.as_partial_reflect(), value.as_partial_reflect(), &Said::default(), Names(&[]));
        assert_eq!((list.data.get("key"), list.data.get("spares")), (Some(&"Item".to_owned()), Some(&"Item".to_owned())));
        assert_eq!(list.arrays.get("spares"), Some(&FieldKind::Data));
        let with_bolt = super::super::with_component("Bolt");
        assert_eq!((list.objects.get("pair"), list.objects.get("chain")), (Some(&with_bolt), Some(&with_bolt)));
        assert!(!list.data.contains_key("pair"), "an object's name isn't a file");
        // An `Option`'s value says what its field says.
        let some = Some(String::new());
        let carried = Said { data: Some("Item"), ..default() };
        let (list, _) = field_list(some.as_partial_reflect(), some.as_partial_reflect(), &carried, Names(&[]));
        assert_eq!(list.data.get("0"), Some(&"Item".to_owned()));

        let data = vec![
            ("Items/Key.data.ron".to_owned(), "Item".to_owned()),
            ("Items/Tape.data.ron".to_owned(), "Item".to_owned()),
            ("Notes/Letter.data.ron".to_owned(), "Note".to_owned()),
        ];
        let mut gate_object = level_object(gate, "Gate");
        gate_object.2 = vec!["Bolt"];
        // An object whose class is called Bolt has no Bolt component.
        let mut lamp_object = level_object(lamp, "Lamp");
        lamp_object.1 = "Bolt".to_owned();
        let objects = vec![gate_object, lamp_object];
        let files = Files { data, objects: objects.clone(), ..default() };
        let draw = |panel: &mut Panel, commands: &mut Commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands);
        let shown = texts(&ctx, &files, draw);
        assert!(["Key", "Spares", "Spare", "Pair", "Chain"].iter().all(|row| shown.iter().any(|text| text == row)), "{shown:?}");
        assert!(!shown.iter().any(|text| text == "set in code"), "{shown:?}");

        crate::asset_picker::open_picker_of(&ctx, "data key");
        panel_frame_input(&ctx, "", default(), &files, draw);
        let listed = panel_frame_input(&ctx, "", default(), &files, draw).2;
        assert!(listed.iter().any(|(text, _)| text == "2 items"), "only the Item files: {listed:?}");
        assert!(!listed.iter().any(|(text, _)| text.contains("Letter")), "not a Note: {listed:?}");
        let tape = listed.iter().find(|(text, _)| text.starts_with("Tape")).unwrap_or_else(|| panic!("Tape in {listed:?}")).1.center();
        click_in_panel(&ctx, &files, "", tape, draw);
        assert_eq!(bolt_of().key, "Items/Tape.data.ron");
        on_menu(&ctx, &files, ("Spares", false), Action::Paste, "[\"Items/Key.data.ron\"]", draw);
        assert_eq!(bolt_of().spares, ["Items/Key.data.ron"]);

        // Only objects with a Bolt.
        for (picked, wanted) in [(lamp, None), (gate, Some(gate))] {
            let scene = PickerScene { picked: Some(("class.pair".into(), picked)), ..default() };
            panel_frame_input(&ctx, "", default(), &Files { objects: objects.clone(), scene, ..default() }, draw);
            assert_eq!(bolt_of().pair, wanted, "picked {picked}");
        }
        on_menu(&ctx, &files, ("Pair", false), Action::Reset, "", draw);
        let (_, refused) = on_menu(&ctx, &files, ("Pair", false), Action::Paste, "\"Lamp\"", draw);
        assert!(refused.is_some() && bolt_of().pair.is_none(), "a lamp of the class Bolt has no Bolt component");
        on_menu(&ctx, &files, ("Pair", false), Action::Paste, "\"Gate\"", draw);
        assert_eq!(bolt_of().pair, Some(gate));
    }

    /// + Add offers the game's components, each as it starts.
    #[test]
    fn add_offers_the_games_components_as_they_start() {
        register();
        let offered = super::super::components::game_components_to_add();
        assert!(offered.contains(&("Shutter".to_owned(), text_of(&Shutter::default()))), "{offered:?}");
    }
}
