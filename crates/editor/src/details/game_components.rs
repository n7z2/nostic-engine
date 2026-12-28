//! Properties' sections for the game's own components (roadmap item 49 part a3): plain
//! Bevy components a game registers with `register_game_component`, kept in a level
//! object's `game_components` as their text. Each one the object has is a section named
//! for it, its fields read by Bevy's reflection and shown as the rows of a class's
//! fields: numbers, check boxes, texts and lists with the very rows class fields have
//! (`class_field_row`), enums as a dropdown of their variants, `Vec2` / `Vec3` as boxes
//! and colours as a swatch, each with its reset arrow and right-click menu (Copy,
//! Paste, Reset to Default), pinned per component and shown by Show Only Changed. What
//! changes is written back as the level writes it, so it's undone, saved and copied to
//! the others selected as the rest of the object. The section's menu has Remove
//! Component; + Add in the Components list offers the game's components. As Unreal's
//! Details shows an actor component's `UPROPERTY`s.

use std::{
    any::TypeId,
    collections::{BTreeMap, BTreeSet},
};

use bevy::{
    prelude::*,
    reflect::{DynamicEnum, DynamicStruct, DynamicTuple, DynamicVariant, ReflectMut, ReflectRef, TypeInfo, TypeRegistry, VariantInfo},
};
use bevy_egui::egui;
use nos_engine::{
    actor::{display_name, FieldKind, FieldList},
    game_state::{apply_whole, default_game_component, read_game_component, write_game_component},
    level::LevelObjectData,
};
use ron::{Number, Value};

use super::{class_field_row, field_row, note, xyz, Files, Panel};
use crate::{colour_picker, details_view, property_menu};

impl Panel<'_, '_> {
    /// A section for each of the game's components the object has, by its name.
    pub(super) fn game_components(&mut self, object: &mut LevelObjectData, entity: Entity, commands: &mut Commands) {
        let names: Vec<String> = object.game_components.keys().cloned().collect();
        let removable = !self.files.playing;
        for name in names {
            let words = search_words(&name, &object.game_components[&name]);
            let of = egui::Id::new((entity, "game component", name.as_str()));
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
/// shown and as in the code, lowercase.
fn search_words(name: &str, text: &str) -> String {
    let Ok(value) = read_game_component(name, text) else { return String::new() };
    let ReflectRef::Struct(fields) = value.reflect_ref() else { return String::new() };
    let names = (0..fields.field_len()).filter_map(|i| fields.name_at(i));
    names.map(|field| format!("{}\n{field}", display_name(field, false))).collect::<Vec<_>>().join("\n").to_lowercase()
}

/// The rows of the game component `name`, from its `text` (written back where a row
/// changes it); a note for one this program doesn't have or can't read, kept as it is.
fn component_rows(ui: &mut egui::Ui, name: &str, text: &mut String, of: egui::Id, files: &Files, commands: &mut Commands) {
    // Its pinned rows are the component's, wherever it is.
    details_view::set_group(ui.ctx(), &details_view::game_component_group(name));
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
    let ReflectMut::Struct(fields) = value.reflect_mut() else {
        note(ui, "Its values are set in code: only a component with named fields shows them here.");
        return;
    };
    let ReflectRef::Struct(defaults) = default.reflect_ref() else { return };
    if fields.field_len() == 0 {
        note(ui, "It has no settings.");
        return;
    }
    // The fields class fields have rows for, as a class's are listed.
    let mut list = FieldList::default();
    for i in 0..defaults.field_len() {
        let (Some(field), Some(usual)) = (defaults.name_at(i), defaults.field_at(i).and_then(simple_value)) else { continue };
        list.defaults.push((field.to_owned(), usual.0));
        if let Some(kind) = usual.1 {
            list.arrays.insert(field.to_owned(), kind);
        }
    }
    let types = files.game_types.read();
    let mut changed = false;
    egui::Grid::new(of.with("rows")).num_columns(3).show(ui, |ui| {
        for i in 0..fields.field_len() {
            let Some(field_name) = fields.name_at(i).map(str::to_owned) else { continue };
            let (Some(field), Some(usual)) = (fields.field_at_mut(i), defaults.field(&field_name)) else { continue };
            let row = Row { list: &list, name: &field_name, of, files, types: &*types };
            changed |= row.show(ui, field, usual, commands);
        }
    });
    drop(types);
    if changed {
        match write_game_component(value.as_partial_reflect()) {
            Ok(written) => *text = written,
            Err(why) => warn!("{name} can't be written: {why}"),
        }
    }
}

/// One field's row, and what it's drawn with.
struct Row<'a, 'w> {
    /// The fields with class fields' rows.
    list: &'a FieldList,
    name: &'a str,
    /// The object and component shown, for the rows' widgets' ids.
    of: egui::Id,
    files: &'a Files<'w>,
    types: &'a TypeRegistry,
}

impl Row<'_, '_> {
    /// Draws the row of `field` (`default` its value in the component's default) and
    /// gives true if it changed it.
    fn show(&self, ui: &mut egui::Ui, field: &mut dyn PartialReflect, default: &dyn PartialReflect, commands: &mut Commands) -> bool {
        let name = self.name.to_owned();
        if let Some((_, usual)) = self.list.defaults.iter().find(|(field, _)| *field == name) {
            let Some((now, _)) = simple_value(field) else { return false };
            let mut values = BTreeMap::new();
            if now != *usual {
                values.insert(name.clone(), now.clone());
            }
            class_field_row(ui, self.list, (&name, usual), &mut values, self.of, self.files, commands);
            let new = values.remove(&name).unwrap_or_else(|| usual.clone());
            return new != now && set_simple(field, &new);
        }
        let label = display_name(&name, false);
        let name_cell = |ui: &mut egui::Ui| drop(ui.label(&label));
        // Before enums: a `Color` is one.
        if let (Some(now), Some(usual)) = (vector_of(field), vector_of(default)) {
            return match (now, usual) {
                (Vector::Three(now), Vector::Three(usual)) => {
                    let mut new = now;
                    field_row(ui, &label, "", name_cell, &mut new, Some(&usual), |ui, v| xyz(ui, v, 0.05, -1.0e6..=1.0e6, ""));
                    new != now && field.try_apply(&Vec3::from_array(new)).is_ok()
                }
                (Vector::Two(now), Vector::Two(usual)) => {
                    let mut new = now;
                    field_row(ui, &label, "", name_cell, &mut new, Some(&usual), |ui, v| xyz(ui, v, 0.05, -1.0e6..=1.0e6, ""));
                    new != now && field.try_apply(&Vec2::from_array(new)).is_ok()
                }
                _ => false,
            };
        }
        if let (Some(now), Some(usual)) = (colour_of(field), colour_of(default)) {
            let mut new = now;
            let id = format!("{:?} {}", self.of, self.name);
            field_row(ui, &label, "", name_cell, &mut new, Some(&usual), |ui, v| drop(colour_picker::swatch(ui, &id, v, true)));
            return new != now && set_colour(field, new);
        }
        let variant = |value: &dyn PartialReflect| match value.reflect_ref() {
            ReflectRef::Enum(value) => Some(value.variant_name().to_owned()),
            _ => None,
        };
        if let (Some(variants), Some(was), Some(usual)) = (variants_of(field), variant(field), variant(default)) {
            let mut chosen = was.clone();
            let id = self.of.with(self.name);
            field_row(ui, &label, "", name_cell, &mut chosen, Some(&usual), |ui, chosen| {
                egui::ComboBox::from_id_salt(id).selected_text(chosen.as_str()).show_ui(ui, |ui| {
                    for variant in variants {
                        ui.selectable_value(chosen, (*variant).to_owned(), *variant);
                    }
                });
            });
            if chosen == was {
                return false;
            }
            let set = set_variant(field, &chosen, self.types);
            if !set {
                property_menu::cannot_paste(ui.ctx(), &label, &chosen);
            }
            return set;
        }
        // Not one of those yet (a struct in it, an `Option`, an entity): as a class's.
        let modified = field.reflect_partial_eq(default) != Some(true);
        if details_view::shows_row(ui, &label, modified) {
            ui.label(&label);
            ui.weak("set in code");
            ui.end_row();
        }
        false
    }
}

/// A number, a check box's bool or a text as class fields keep it (`ron::Value`), or a
/// list of them with its elements' kind.
fn simple_value(field: &dyn PartialReflect) -> Option<(Value, Option<FieldKind>)> {
    if let ReflectRef::List(list) = field.reflect_ref() {
        let kind = kind_of(item_type(field)?)?;
        let items = list.iter().map(scalar_value).collect::<Option<Vec<_>>>()?;
        return Some((Value::Seq(items), Some(kind)));
    }
    Some((scalar_value(field)?, None))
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

fn scalar_value(field: &dyn PartialReflect) -> Option<Value> {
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

/// `value` as a value of `ty` (a number of that type, kept within what it can hold).
fn reflect_value(ty: TypeId, value: &Value) -> Option<Box<dyn PartialReflect>> {
    match value {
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

/// Sets a number, bool, text or list of them to `value`; false if it can't be.
fn set_simple(field: &mut dyn PartialReflect, value: &Value) -> bool {
    if let Some(item) = item_type(field) {
        let Value::Seq(items) = value else { return false };
        let Some(items) = items.iter().map(|item_value| reflect_value(item, item_value)).collect::<Option<Vec<_>>>() else { return false };
        let ReflectMut::List(list) = field.reflect_mut() else { return false };
        while list.pop().is_some() {}
        items.into_iter().for_each(|item| list.push(item));
        return true;
    }
    let Some(ty) = field.get_represented_type_info().map(TypeInfo::type_id) else { return false };
    reflect_value(ty, value).is_some_and(|new| field.try_apply(new.as_ref()).is_ok())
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

    use nos_engine::{game_state::GameStateAppExt, level::ObjectKind};

    use super::*;
    use crate::{
        array_field,
        details::tests::{click_in_panel, on_section, panel_frame_input},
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
        /// Not one Properties has rows for yet.
        rest: Transform,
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
            }
        }
    }

    #[derive(Reflect, Clone, Copy, Debug, PartialEq)]
    enum ShutterStyle {
        Roll,
        Fold { panels: u32 },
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
    /// its variant, and a field of a kind without rows yet "set in code".
    #[test]
    fn a_game_components_fields_show_as_rows() {
        register();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let object = RefCell::new(with_shutter(&Shutter::default()));
        let files = Files::default();
        let shown = texts(&ctx, &files, |panel, commands| panel.game_components(&mut object.borrow_mut(), Entity::PLACEHOLDER, commands));
        for row in ["SHUTTER", "Open", "Speed", "Slats", "Label", "Stops", "Style", "Roll", "Offset", "X", "Tint", "Rest", "set in code"] {
            assert!(shown.iter().any(|text| text == row), "{row} in {shown:?}");
        }
        assert_eq!(shutter_of(&object.borrow()), Shutter::default(), "nothing changed by showing it");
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
            rest: Transform::IDENTITY,
        };
        assert_eq!(shutter_of(&object.borrow()), pasted);
        assert_eq!(object.borrow().game_components["Shutter"], text_of(&pasted), "as the level writes it");
        for row in ["Speed", "Style", "Tint"] {
            choose(row, Action::Reset, "");
        }
        let reset = Shutter { speed: 2.0, style: ShutterStyle::Roll, tint: Color::srgb(1.0, 1.0, 1.0), ..pasted };
        assert_eq!(shutter_of(&object.borrow()), reset);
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

    /// + Add offers the game's components, each as it starts.
    #[test]
    fn add_offers_the_games_components_as_they_start() {
        register();
        let offered = super::super::components::game_components_to_add();
        assert!(offered.contains(&("Shutter".to_owned(), text_of(&Shutter::default()))), "{offered:?}");
    }
}
