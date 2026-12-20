//! The points of a model in its tab: those added to it ([`ModelPoint`]), listed, made,
//! named, placed and deleted, with a model tried on the chosen one; and the bones and
//! empties its file has.

use nos_engine::{
    actor::{place_of_part, place_of_point, places_of_points, PointPlace},
    import::{trouble_with, ModelPoint, PointTrouble},
    widget::look::ModelPlace,
};

use super::*;
use crate::{
    asset_picker::{dropdown_button, dropdown_menu, search_box},
    details::field,
};

/// How tall a list in the side gets before it scrolls.
const LIST: f32 = 220.0;

/// What the model itself is called where a point can be on it or a part of it.
const ITSELF: &str = "The model itself";

/// Where `point` is from the model's root.
pub(super) fn place(world: &World, root: Entity, point: &ModelPoint, model: &ModelImport) -> Option<Transform> {
    place_of_point(world, root, point, model)
}

/// Puts `point` where `to` is from the model's root; not if the part it's on is gone.
pub(super) fn put(world: &World, root: Entity, point: &mut ModelPoint, to: Transform, model: &ModelImport) -> bool {
    let Some(on) = place_of_part(world, root, &point.on, model) else { return false };
    point.put(from_part(on, to), model.scale);
    round(point);
    true
}

/// Where `to` is from the part at `on`.
fn from_part(on: Transform, to: Transform) -> Transform {
    let back = on.rotation.inverse();
    Transform { translation: back * (to.translation - on.translation), rotation: (back * to.rotation).normalize(), ..default() }
}

/// No more digits than mean something: a hundredth of a millimetre or so, and of a degree.
fn round(point: &mut ModelPoint) {
    let digits = |number: f32, steps: f32| (number * steps).round() / steps + 0.0;
    point.turn = point.turn.map(|degrees| digits(degrees, 1000.0));
    let largest = point.at.iter().fold(0.0f32, |largest, each| largest.max(each.abs()));
    let steps = if largest > 10.0 { 1e3 } else { 1e5 };
    point.at = point.at.map(|metres| digits(metres, steps));
}

/// A name no other of `points` has: "Point", "Point 2".
fn free_name(points: &[ModelPoint], wanted: &str) -> String {
    // "Hand 2" goes on with "Hand 3".
    let stem = wanted.rsplit_once(' ').filter(|(stem, number)| !stem.is_empty() && number.parse::<u32>().is_ok()).map_or(wanted, |(stem, _)| stem);
    let taken = |name: &str| points.iter().any(|point| point.name == name);
    if !taken(wanted) {
        return wanted.to_owned();
    }
    (2..).map(|nth| format!("{stem} {nth}")).find(|name| !taken(name)).unwrap_or_default()
}

/// A new point on the part `on`; gives which it is.
pub(super) fn add(points: &mut Vec<ModelPoint>, on: &str) -> Option<usize> {
    let name = free_name(points, "Point");
    points.push(ModelPoint { name, on: on.to_owned(), ..default() });
    Some(points.len() - 1)
}

/// Another one like the `nth` after it; gives which it is.
pub(super) fn duplicate(points: &mut Vec<ModelPoint>, nth: usize) -> Option<usize> {
    let mut copy = points.get(nth)?.clone();
    copy.name = free_name(points, &copy.name);
    points.insert(nth + 1, copy);
    Some(nth + 1)
}

/// Takes the `nth` away; gives none to choose then.
pub(super) fn delete(points: &mut Vec<ModelPoint>, nth: usize) -> Option<usize> {
    if nth < points.len() {
        points.remove(nth);
    }
    None
}

/// Which of those `now` is the `nth` of those `before`: where only that one was changed,
/// it's in its place; else the same one, or the only one called the same.
pub(super) fn find_again<T: PartialEq>(before: &[T], nth: usize, now: &[T], called_the_same: impl Fn(&T, &T) -> bool) -> Option<usize> {
    let one = before.get(nth)?;
    if before.len() == now.len() && before.iter().zip(now).enumerate().all(|(at, (a, b))| at == nth || a == b) {
        return Some(nth);
    }
    let only = |of: &[T], is: &dyn Fn(&T) -> bool| {
        let mut found = of.iter().enumerate().filter(|(_, point)| is(point)).map(|(at, _)| at);
        found.next().filter(|_| found.next().is_none())
    };
    let named = |other: &T| called_the_same(other, one);
    only(now, &|point| point == one).or_else(|| only(before, &named).and_then(|_| only(now, &named)))
}

fn names_of(places: &[ModelPlace]) -> Vec<String> {
    places.iter().map(|place| place.name.clone()).collect()
}

/// Where a model's points were found, so that its parts are gone through again only once
/// something about them changed: that takes a while with hundreds.
pub(super) struct Found {
    facts: Arc<ModelFacts>,
    points: Vec<ModelPoint>,
    as_read: ModelImport,
    places: Vec<Option<PointPlace>>,
}

/// Where the added points are now.
fn places(one: &mut OpenModel, world: &World, root: Entity, facts: &Arc<ModelFacts>) -> Vec<Option<PointPlace>> {
    let (points, as_read) = (one.settings.model().points, one.settings.as_read(world));
    let same = |found: &&Found| Arc::ptr_eq(&found.facts, facts) && found.points == points && found.as_read == as_read;
    if let Some(found) = one.found.as_ref().filter(same) {
        let now: Vec<_> = found.places.iter().map(|place| place.and_then(|place| PointPlace::of(world, root, place.part, place.on_part))).collect();
        // (Its parts may have come anew.)
        if now.iter().zip(&found.places).all(|(now, before)| now.is_some() == before.is_some()) {
            return now;
        }
    }
    let places = places_of_points(world, root, &points, &as_read);
    one.found = Some(Found { facts: facts.clone(), points, as_read, places: places.clone() });
    places
}

/// What can be clicked in the picture, and where it is: the added points, the file's
/// empties with them, and its bones where those show; also what's chosen, shown or not.
pub(super) fn seen(one: &mut OpenModel, world: &World, root: Option<Entity>, show: &ModelShow) -> Vec<(Chosen, PointPlace)> {
    let (Some(root), Some(facts)) = (root, one.facts.clone()) else { return Vec::new() };
    let places = places(one, world, root, &facts);
    let is = |of: &Chosen| one.chosen.as_ref() == Some(of);
    let added = places.into_iter().enumerate().filter_map(|(nth, place)| Some((Chosen::Point(nth), place?)));
    let mut seen: Vec<_> = added.filter(|(of, _)| show.points || is(of)).collect();
    for of_file in &facts.places {
        let of = Chosen::Place(of_file.name.clone());
        let part = || facts.parts.iter().any(|part| part.name == of_file.name);
        if is(&of) || if of_file.bone { show.bones } else { show.points && !part() } {
            seen.extend(PointPlace::of(world, root, of_file.entity, Transform::IDENTITY).map(|place| (of, place)));
        }
    }
    seen
}

/// How far the gizmo's arrows reach, in points (`GizmoVisuals`' own size).
const GIZMO_SIZE: f32 = 75.0;

/// The names of the added points and of what's chosen, beside them, on a dark plate: a
/// model can have any colour. The chosen one's is out of its gizmo's way.
pub(super) fn names(ui: &egui::Ui, rect: egui::Rect, one: &OpenModel, look: &ModelLook, seen: &[(Chosen, PointPlace)]) {
    let points = one.settings.model().points;
    for (of, place) in seen {
        let chosen = one.chosen.as_ref() == Some(of);
        let name = match of {
            Chosen::Point(nth) => points.get(*nth).map(|point| point.name.as_str()),
            Chosen::Place(name) => Some(name.as_str()).filter(|_| chosen),
            Chosen::Part(_) | Chosen::Event(_) => None,
        };
        let (Some(name), Some(at)) = (name, look.in_picture(place.now.translation)) else { continue };
        let colour = if chosen { theme::ACCENT_LIGHT } else { theme::TEXT };
        let (align, aside) = match (chosen, of) {
            (true, Chosen::Point(_)) => (egui::Align2::CENTER_TOP, egui::vec2(0.0, GIZMO_SIZE)),
            (true, _) => (egui::Align2::RIGHT_TOP, egui::vec2(-14.0, 14.0)),
            _ => (egui::Align2::LEFT_BOTTOM, egui::vec2(12.0, -12.0)),
        };
        let painter = ui.painter_at(rect);
        let text = painter.layout_no_wrap(name.to_owned(), egui::FontId::proportional(12.0), colour);
        let plate = align.anchor_size(on_screen(rect, at) + aside, text.size());
        painter.rect_filled(plate.expand2(egui::vec2(5.0, 2.0)), 3.0, egui::Color32::from_black_alpha(190));
        painter.galley(plate.min, text, colour);
    }
}

fn name_request() -> egui::Id {
    egui::Id::new("name a model's point")
}

/// The chosen point's name is typed next.
pub(super) fn ask_name(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(name_request(), true));
}

/// The points added to the model, the chosen one's settings, and what's tried on it.
pub(super) fn rows(panel: &mut Panel, one: &mut OpenModel, model: &mut ModelImport, (world, root): (&World, Option<Entity>), commands: &mut Commands) {
    let places = one.facts.as_ref().map(|facts| facts.places.clone()).unwrap_or_default();
    let names = names_of(&places);
    // Nothing is missing while the model is still being read.
    let known = one.facts.is_some();
    let trouble = if known { trouble_with(&model.points, &names) } else { vec![None; model.points.len()] };
    let as_read = one.settings.as_read(world);
    let saved = if let ImportSettings::Model(saved) = &one.settings.saved { saved.points.clone() } else { Vec::new() };
    panel.section("Points", "attach socket add name place turn try on", |ui, files| {
        if model.points.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new("Places on it to attach things to, besides its bones and empties.").color(theme::TEXT_DIM)).wrap());
        }
        for (nth, point) in model.points.iter().enumerate() {
            let chosen = one.chosen == Some(Chosen::Point(nth));
            let on = if point.on.is_empty() { ITSELF } else { &point.on };
            let (icon, color) = match &trouble[nth] {
                Some(_) => (icons::WARNING, theme::WARNING),
                None => (icons::PUSH_PIN, theme::ACCENT),
            };
            let row = theme::Row { depth: 0, open: None, icon, color, text: &point.name, note: on, selected: chosen, faded: false, room: 0.0 };
            let row = row.show(ui, ui.id().with(("point", nth))).0;
            let row = match &trouble[nth] {
                Some(trouble) => row.on_hover_text(sentence(&trouble.said(point))),
                None => row,
            };
            if row.clicked() {
                one.chosen = (!chosen).then_some(Chosen::Point(nth));
            }
        }
        let chosen = one.chosen.clone();
        let mut then = None;
        ui.horizontal(|ui| {
            let on = match &chosen {
                Some(Chosen::Place(name)) => name.clone(),
                Some(Chosen::Part(nth)) => one.facts.as_ref().and_then(|facts| facts.parts.get(*nth)).map(|part| part.name.clone()).filter(|name| names.contains(name)).unwrap_or_default(),
                _ => String::new(),
            };
            let hint = if on.is_empty() { "A new point, on the model itself. With a bone or a part chosen first, it's on that".to_owned() } else { format!("A new point on {on}") };
            if ui.button(format!("{}  Add Point", icons::PLUS)).on_hover_text(hint).clicked() {
                then = add(&mut model.points, &on);
                ask_name(ui.ctx());
            }
            let Some(Chosen::Point(nth)) = chosen else { return };
            let keys = |tip: &str, command| shortcuts::with_keys(ui.ctx(), tip, Key::Menu(command));
            let (again, away) = (keys("Duplicate", crate::menu::MenuCommand::Duplicate), keys("Delete", crate::menu::MenuCommand::Delete));
            if theme::icon_button(ui, icons::COPY, &again).clicked() {
                then = duplicate(&mut model.points, nth);
            } else if theme::icon_button(ui, icons::TRASH, &away).clicked() {
                delete(&mut model.points, nth);
                one.chosen = None;
            }
        });
        if let Some(nth) = then {
            one.chosen = Some(Chosen::Point(nth));
            return; // its rows from the next frame on
        }
        if let Some(Chosen::Point(nth)) = one.chosen {
            if let Some(Some(trouble)) = trouble.get(nth) {
                let said = model.points.get(nth).map(|point| sentence(&trouble.said(point))).unwrap_or_default();
                ui.add(egui::Label::new(egui::RichText::new(format!("{}  {said}", icons::WARNING)).color(theme::WARNING)).wrap());
            }
            if let Some(point) = model.points.get_mut(nth) {
                let before = point.on.clone();
                details::grid(ui, "model point", |ui| point_rows(ui, nth, point, saved.get(nth).map(|saved| saved.name.clone()), &places, as_read.scale));
                if point.on != before {
                    stay(world, root, point, &before, &as_read);
                }
            }
        }
        let gone = |nth: usize| matches!(trouble.get(nth), Some(Some(PointTrouble::PartGone)));
        if matches!(one.chosen, Some(Chosen::Place(_))) || matches!(one.chosen, Some(Chosen::Point(nth)) if !gone(nth)) {
            details::grid(ui, "try on point", |ui| {
                let hint = "A model shown there while you look, to see how it sits. It's in no level, and isn't kept";
                field(ui, "Try On", hint, &mut one.tried, &None, |ui, tried| files.try_on_picker(ui, tried, commands));
            });
        }
    });
}

/// One of the model's own points, as its settings show it.
fn point_rows(ui: &mut egui::Ui, nth: usize, point: &mut ModelPoint, saved_name: Option<String>, places: &[ModelPlace], scale: f32) {
    let usual = ModelPoint::default();
    name_field(ui, ("point name", nth), &mut point.name, saved_name, "What game code calls it: transform.attach_to(lamp, car, \"Roof\")");
    let hint = "What it moves with: a bone, or a part or an empty of the file";
    field(ui, "On", hint, &mut point.on, &usual.on, |ui, on| part_dropdown(ui, on, places));
    let mut at = point.at.map(|metres| metres * scale);
    field(ui, "Location", "From what it's on, along that one's own axes", &mut at, &usual.at, |ui, at| {
        details::xyz(ui, at, 0.005, -1000.0..=1000.0, " m");
    });
    if at != point.at.map(|metres| metres * scale) {
        point.at = at.map(|metres| metres / scale);
    }
    field(ui, "Rotation", "From the way what it's on is turned", &mut point.turn, &usual.turn, |ui, turn| {
        details::xyz(ui, turn, 0.5, f32::NEG_INFINITY..=f32::INFINITY, "°");
    });
}

/// The name of a point or an event, typed at once if that was asked for ([`ask_name`]).
pub(super) fn name_field(ui: &mut egui::Ui, id: (&str, usize), name: &mut String, saved_name: Option<String>, hint: &str) {
    let as_saved = saved_name.unwrap_or_else(|| name.clone());
    field(ui, "Name", hint, name, &as_saved, |ui, name| {
        let typed = ui.add(egui::TextEdit::singleline(name).id(ui.id().with(id)).desired_width(200.0));
        if ui.data_mut(|d| d.remove_temp::<bool>(name_request())).is_some() {
            typed.request_focus();
            let mut state = egui::TextEdit::load_state(ui.ctx(), typed.id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(egui::text::CCursor::default(), egui::text::CCursor::new(name.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), typed.id);
        }
        if typed.lost_focus() {
            // Without a name there's no way to call it.
            *name = Some(name.trim()).filter(|name| !name.is_empty()).map_or(as_saved.clone(), str::to_owned);
        }
    });
}

/// `point` stays where it is as it's put on another part than `before`.
fn stay(world: &World, root: Option<Entity>, point: &mut ModelPoint, before: &str, model: &ModelImport) {
    let Some(root) = root else { return };
    let was = ModelPoint { on: before.to_owned(), ..point.clone() };
    if let Some(at) = place(world, root, &was, model) {
        put(world, root, point, at, model);
    }
}

/// Which part of the file a point is on.
fn part_dropdown(ui: &mut egui::Ui, on: &mut String, places: &[ModelPlace]) {
    let popup = ui.id().with("part of a point");
    let there = on.is_empty() || places.iter().any(|place| place.name == *on);
    let (text, colour) = match (on.as_str(), there) {
        ("", _) => (ITSELF.to_owned(), theme::TEXT),
        (on, true) => (on.to_owned(), theme::TEXT),
        (on, false) => (format!("{on} (missing)"), theme::WARNING),
    };
    let button = dropdown_button(ui, popup, &text, colour, 200.0);
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(220.0);
        let find = search_box(ui, popup, "Search parts").0.to_lowercase();
        egui::ScrollArea::vertical().max_height(LIST).show(ui, |ui| {
            let all = [""].into_iter().chain(places.iter().map(|place| place.name.as_str()));
            for part in all.filter(|part| part.to_lowercase().contains(&find)) {
                if ui.radio(on == part, if part.is_empty() { ITSELF } else { part }).clicked() {
                    *on = part.to_owned();
                    ui.memory_mut(|m| m.close_popup());
                }
            }
        });
    });
}

/// The bones and empties the file has: things can be attached to each by its name.
pub(super) fn file_rows(panel: &mut Panel, one: &mut OpenModel) {
    let Some(facts) = one.facts.clone().filter(|facts| !facts.places.is_empty()) else { return };
    panel.section("Bones and Objects in the File", "skeleton empties attach points", |ui, _| {
        egui::ScrollArea::vertical().id_salt("places of the file").max_height(LIST).show(ui, |ui| {
            let mut depths: Vec<usize> = Vec::new();
            for (nth, place) in facts.places.iter().enumerate() {
                let depth = place.on.map_or(0, |on| depths[on] + 1);
                depths.push(depth);
                let of = Chosen::Place(place.name.clone());
                let chosen = one.chosen.as_ref() == Some(&of);
                let mesh = facts.parts.iter().any(|part| part.name == place.name);
                let (icon, color) = match (place.bone, mesh) {
                    (true, _) => (icons::BONE, theme::TEXT_DIM),
                    (_, true) => (icons::CUBE, theme::kind::MODEL),
                    _ => (icons::PLUS, theme::TEXT_DIM),
                };
                let row = theme::Row { depth: depth.min(8), open: None, icon, color, text: &place.name, note: "", selected: chosen, faded: false, room: 0.0 };
                if row.show(ui, ui.id().with(("place", nth))).0.on_hover_text(&place.name).clicked() {
                    one.chosen = (!chosen).then_some(of);
                }
            }
        });
    });
}

/// With a capital at its start.
pub(super) fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}
