//! Properties' Components list, at the top as Unreal's Details has it: the object
//! itself (its root) and under it what it holds (a model, a light, a sound,
//! particles, a collision volume), with **+ Add** to add one. Choosing a component
//! shows its own settings below instead of the object's; changing them changes the
//! object's data (`LevelObjectData::components`), so they're saved, undone and kept
//! in prefabs with it. + Add also offers the game's own components, put on the one
//! chosen (the object, or one of its components: Bevy components on its entity, each a
//! section of its settings), and the game's component classes (C++ `nos::Component`): a
//! component with that class on it, whose settings show in its Game Class section, as
//! Unreal's Add Component lists a project's own.

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    actor::ActorRegistry,
    level::{
        components::{component_light_mobility, COMPONENT_KINDS},
        LevelObjectData, ObjectComponentData, ObjectKind,
    },
};

use super::Panel;
use crate::theme::{self, icons};

/// The icon and colour a component's kind shows with (as Scene shows objects of it).
fn look_of(component: &ObjectComponentData) -> (&'static str, egui::Color32) {
    match component.kind_name() {
        "Empty" if component.actor.is_some() => (icons::PUZZLE_PIECE, theme::kind::EVENT),
        "Collision Volume" => (icons::BOUNDING_BOX, theme::kind::EVENT),
        "Empty" => (icons::CROSSHAIR_SIMPLE, theme::kind::EVENT),
        _ => crate::outliner::look_of(&component.kind, false),
    }
}

/// The icon of a kind + Add offers.
fn icon_of(kind: &str) -> &'static str {
    ObjectComponentData::new(kind, kind).map_or(icons::CUBE, |made| look_of(&made).0)
}

/// What a component is called beside its name: its kind's, or for one that's only a
/// place with a class, its class's.
fn kind_label(component: &ObjectComponentData) -> &str {
    match (&component.actor, component.kind_name()) {
        (Some(actor), "Empty") => actor.class.as_str(),
        (_, kind) => kind,
    }
}

/// The game's own components (`register_game_component`), each with its text as it
/// starts, for + Add.
pub(crate) fn game_components_to_add() -> Vec<(String, String)> {
    let with_default = |name: &str| {
        let default = nos_engine::game_state::default_game_component(name)?;
        Some((name.to_owned(), nos_engine::game_state::write_game_component(default.as_partial_reflect()).ok()?))
    };
    nos_engine::game_state::game_component_names().into_iter().filter_map(with_default).collect()
}

/// The game's component classes, by name, for + Add.
pub(crate) fn component_classes(classes: &ActorRegistry) -> Vec<String> {
    classes.0.iter().filter(|(_, class)| class.component).map(|(name, _)| name.clone()).collect()
}

/// The list: + Add, then (once it has some) the object as its root and each component
/// under it. `chosen` is the component whose settings show (`None`: the object's); a
/// click chooses another, the bin on a row takes it away. An object without any shows
/// only the title and + Add, to keep its settings in sight. Several objects selected
/// show only the main one's settings: the list is for one. + Add offers the kinds,
/// then the game's own components (`game`, each with its text as it starts), put on the
/// one chosen, the object or a component (its section shows in that one's settings; each
/// has one of each, as a Bevy entity), then the game's component `classes`.
pub(crate) fn list(
    ui: &mut egui::Ui,
    object: &mut LevelObjectData,
    chosen: &mut Option<String>,
    enabled: bool,
    (game, classes): (&[(String, String)], &[String]),
) {
    if chosen.as_ref().is_some_and(|name| !object.components.iter().any(|c| &c.name == name)) {
        *chosen = None;
    }
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Components").font(theme::bold(12.0)).color(theme::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                let add = egui::RichText::new(format!("{}  Add", icons::PLUS)).font(theme::bold(12.5));
                ui.menu_button(add, |ui| {
                    theme::menu_heading(ui, "ADD A COMPONENT");
                    for kind in COMPONENT_KINDS {
                        if theme::menu_row(ui, icon_of(kind), kind, "", true).clicked() {
                            *chosen = object.add_component(kind);
                        }
                    }
                    if !game.is_empty() {
                        theme::menu_heading(ui, "GAME COMPONENTS");
                    }
                    // On the component chosen, else on the object.
                    let on = chosen.as_ref().and_then(|name| object.components.iter().position(|c| &c.name == name));
                    let texts = match on {
                        Some(i) => &mut object.components[i].game_components,
                        None => &mut object.game_components,
                    };
                    for (name, text) in game {
                        let has = texts.contains_key(name);
                        if theme::menu_line(ui, icons::PUZZLE_PIECE, name, "", !has, "It has one already").clicked() {
                            texts.insert(name.clone(), text.clone());
                        }
                    }
                    if !classes.is_empty() {
                        theme::menu_heading(ui, "GAME CLASSES");
                    }
                    for class in classes {
                        if theme::menu_row(ui, icons::PUZZLE_PIECE, class, "", true).clicked() {
                            *chosen = Some(object.add_component_of_class(class));
                        }
                    }
                })
                .response
                .on_hover_text("Add a component: a model, a light, a sound, particles, a collision volume (with its own place), one of the game's own components (on the object, or on the component chosen), or one of its component classes")
                .on_disabled_hover_text("Not while playing");
            });
        });
    });
    if object.components.is_empty() {
        *chosen = None;
        ui.add_space(2.0);
        return;
    }
    let frame = egui::Frame::new().fill(theme::BG_SECTION).corner_radius(6.0).inner_margin(egui::Margin::symmetric(4, 4));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (icon, colour) = crate::outliner::look_of(&object.kind, object.actor.is_some());
        let root = format!("{}  (root)", object.name);
        let (response, _) = row(ui, (icon, colour), &root, kind_name(&object.kind), chosen.is_none(), 0.0);
        if response.clicked() {
            *chosen = None;
        }
        let mut moved = enabled.then(|| take_drop(ui, &response, &object.components, None)).flatten();
        let mut gone = None;
        for (i, depth) in tree(&object.components) {
            let component = &object.components[i];
            let selected = chosen.as_deref() == Some(component.name.as_str());
            let (response, bin) = row(ui, look_of(component), &component.name, kind_label(component), selected, 16.0 * depth as f32);
            if response.clicked() {
                *chosen = Some(component.name.clone());
            }
            if bin && enabled {
                gone = Some(i);
            }
            if enabled {
                response.dnd_set_drag_payload(Dragged(component.name.clone()));
                if response.dragged() {
                    theme::drag_label(ui, look_of(component).0, &component.name);
                }
                moved = moved.or_else(|| take_drop(ui, &response, &object.components, Some(&component.name)));
            }
        }
        if let Some((dragged, onto)) = moved {
            put_on(&mut object.components, &dragged, onto.as_deref());
        }
        if let Some(i) = gone {
            let removed = object.components.remove(i);
            if chosen.as_deref() == Some(removed.name.as_str()) {
                *chosen = None;
            }
            // What was on it is on what it was on (Unreal's components tree keeps them).
            for other in &mut object.components {
                if other.on_component() == Some(removed.name.as_str()) {
                    other.attach = removed.attach.clone().filter(|_| removed.on_component().is_some());
                }
            }
        }
    });
    ui.add_space(4.0);
}

/// A component's row being dragged in the list: its name.
#[derive(Clone)]
struct Dragged(String);

/// A component dropped on the row `response` (`onto` a component by its name, or the
/// root for none), as Unreal's components tree attaches one dragged onto another:
/// what's dropped and onto what. Not onto itself nor one that's on it.
fn take_drop(ui: &egui::Ui, response: &egui::Response, components: &[ObjectComponentData], onto: Option<&str>) -> Option<(String, Option<String>)> {
    let dragged = response.dnd_hover_payload::<Dragged>()?.0.clone();
    if let Some(onto) = onto {
        if is_on(components, onto, &dragged) {
            return None;
        }
    }
    theme::drop_mark(ui, response.rect);
    response.dnd_release_payload::<Dragged>()?;
    Some((dragged, onto.map(str::to_owned)))
}

/// Whether the component `name` is `on`, or on what's on it, and so on (or is it).
fn is_on(components: &[ObjectComponentData], name: &str, on: &str) -> bool {
    let mut at = Some(name);
    for _ in 0..=components.len() {
        let Some(now) = at else { return false };
        if now == on {
            return true;
        }
        at = components.iter().find(|c| c.name == now).and_then(ObjectComponentData::on_component);
    }
    false
}

/// Puts the component `name` on the component `onto` (on its object for none), where
/// it is: its transform is worked out from the level as it's set (`set_object`). A
/// point of what it was on isn't one of the new one's.
pub(crate) fn put_on(components: &mut [ObjectComponentData], name: &str, onto: Option<&str>) {
    let Some(component) = components.iter_mut().find(|c| c.name == name) else { return };
    if component.on_component() == onto && onto.is_some() {
        return;
    }
    component.attach = onto.map(|onto| nos_engine::level::LevelAttach::to(onto));
}

/// The component `old` renamed `new`: those on it are on it by its new name.
pub(crate) fn follow_rename(components: &mut [ObjectComponentData], old: &str, new: &str) {
    for attach in components.iter_mut().filter_map(|c| c.attach.as_mut()) {
        if attach.to == old {
            attach.to = new.to_owned();
        }
    }
}

/// The components in the list's order, as a tree: each one under what it's on, with how
/// far in it is (1 under the root). One on a component that isn't there, or in a loop,
/// is under the root, as the engine puts it there.
fn tree(components: &[ObjectComponentData]) -> Vec<(usize, usize)> {
    let parent = |i: usize| components.iter().position(|c| Some(c.name.as_str()) == components[i].on_component()).filter(|p| *p != i);
    // Under its parent only if going up from it comes to the root.
    let reaches_root = |i: usize| {
        let mut at = i;
        for _ in 0..=components.len() {
            match parent(at) {
                None => return true,
                Some(up) => at = up,
            }
        }
        false
    };
    let under = |i: usize| parent(i).filter(|_| reaches_root(i));
    fn walk(rows: &mut Vec<(usize, usize)>, of: Option<usize>, depth: usize, n: usize, under: &dyn Fn(usize) -> Option<usize>) {
        for i in (0..n).filter(|i| under(*i) == of) {
            rows.push((i, depth));
            walk(rows, Some(i), depth + 1, n, under);
        }
    }
    let mut rows = Vec::new();
    walk(&mut rows, None, 1, components.len(), &under);
    rows
}

/// What an object's kind is called in the list, beside its name.
fn kind_name(kind: &ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Model { .. } => "Model",
        ObjectKind::Primitive { .. } => "Shape",
        ObjectKind::PointLight { .. } => "Point Light",
        ObjectKind::SpotLight { .. } => "Spot Light",
        ObjectKind::Sound(_) => "Sound",
        ObjectKind::Particles(_) => "Particles",
        ObjectKind::Empty => "Empty",
        _ => "",
    }
}

/// One row: its icon, name and kind, lit when `selected`, `indent` in from the left;
/// a component's (indented) has a bin at its right when hovered. Gives the row and
/// whether its bin was clicked.
fn row(ui: &mut egui::Ui, (icon, colour): (&str, egui::Color32), name: &str, kind: &str, selected: bool, indent: f32) -> (egui::Response, bool) {
    let height = 22.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name));
    let mut bin = false;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 4.0, theme::SELECTED);
        } else if response.hovered() {
            painter.rect_filled(rect, 4.0, theme::BG_HOVER);
        }
        let middle = rect.center().y;
        let left = rect.left() + 6.0 + indent;
        if indent > 0.0 {
            // A short line from the root, as a tree's.
            let line = egui::Stroke::new(1.0_f32, theme::TEXT_DIM.gamma_multiply(0.5));
            painter.line_segment([egui::pos2(left - 9.0, rect.top()), egui::pos2(left - 9.0, middle)], line);
            painter.line_segment([egui::pos2(left - 9.0, middle), egui::pos2(left - 3.0, middle)], line);
        }
        painter.text(egui::pos2(left + 7.0, middle), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(13.0), colour);
        let text = if selected { egui::Color32::WHITE } else { theme::TEXT };
        painter.text(egui::pos2(left + 20.0, middle), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(13.0), text);
        let kind_at = egui::pos2(rect.right() - if indent > 0.0 { 28.0 } else { 8.0 }, middle);
        painter.text(kind_at, egui::Align2::RIGHT_CENTER, kind, egui::FontId::proportional(11.5), theme::TEXT_DIM);
    }
    if indent > 0.0 && (response.hovered() || selected) {
        let bin_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - 12.0, rect.center().y), egui::vec2(18.0, 18.0));
        let button = egui::Button::new(egui::RichText::new(icons::TRASH).size(13.0)).frame(false);
        bin = ui.put(bin_rect, button).on_hover_text("Remove this component").clicked();
    }
    (response, bin)
}

/// A component's own settings, in the sections an object of its kind has: its name,
/// its place from the object, its kind's, its class (the game's component
/// classes, `classes`) and its game components. `of_static`: its object is Static (a light baked on one that
/// isn't lights as Dynamic, which its Light section says).
pub(crate) fn sections(
    panel: &mut Panel,
    component: &mut LevelObjectData,
    entity: Entity,
    (taken, of_static): (&[String], bool),
    classes: &ActorRegistry,
    commands: &mut Commands,
) {
    panel.section("Component", "name rename", |ui, _| {
        super::grid(ui, "component", |ui| {
            let id = egui::Id::new(("component name", entity));
            let typing = id.with("typed");
            let typed = ui.memory(|m| m.has_focus(id)).then(|| ui.data(|d| d.get_temp::<String>(typing))).flatten();
            let mut text = typed.unwrap_or_else(|| component.name.clone());
            ui.label("Name").on_hover_text("What it's listed as, and what game code finds it by (components.find)");
            let response = ui.add(egui::TextEdit::singleline(&mut text).id(id).desired_width(f32::INFINITY));
            if response.has_focus() {
                ui.data_mut(|d| d.insert_temp(typing, text));
            } else {
                // As an object's: on Enter or leaving the box, not to one that's empty or taken.
                let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                let name = text.trim();
                if response.lost_focus() && !escape && !name.is_empty() && !taken.iter().any(|t| t == name) {
                    component.name = name.to_owned();
                }
                ui.data_mut(|d| d.remove::<String>(typing));
            }
            ui.end_row();
        });
    });
    panel.section("Transform", "location position rotation scale size ratio", |ui, _| {
        let old = Transform::from(&component.transform);
        let mut new = old;
        super::transform_rows(ui, &mut new, false, None);
        if new != old {
            component.transform = (&new).into();
        }
    });
    panel.model(component, commands);
    if matches!(component.kind, ObjectKind::Model { .. }) {
        let on = &mut component.affects_navigation;
        panel.section("Collision", "affects navigation nav mesh solid", |ui, _| {
            super::grid(ui, "component collision", |ui| super::affects_navigation_row(ui, on));
        });
    }
    if matches!(component.kind, ObjectKind::Model { animated: true, .. }) {
        let states = &mut component.animation_states;
        panel.section("Animation", "states state machine", |ui, files| super::animation_states_row(ui, states, files, commands));
    }
    let set = match &component.kind {
        ObjectKind::PointLight { mode, .. } | ObjectKind::SpotLight { mode, .. } => Some(*mode),
        _ => None,
    };
    let dynamic = set.is_some_and(|set| set != component_light_mobility(set, of_static));
    let said = dynamic.then_some("Lights as Dynamic: its object is Movable. Make the object Static to bake it.");
    panel.light_noted(component, said);
    panel.sound(component, entity, commands);
    panel.particles(component, commands);
    if component.volume.is_some() || component.kind == ObjectKind::Empty {
        panel.collision_volume(component);
    }
    panel.component_class(component, entity, classes, commands);
    // Its own game components, as an object's.
    let of = (entity, component.name.clone());
    panel.game_components(component, of, commands);
    attach(panel, component);
}

/// What a component is at on what it's on (Unreal: a component's Sockets > Parent
/// Socket): a point of that one's model, keeping its Transform, from the point. Which
/// one it's on is chosen by dragging it in the list. Only when that one has points.
fn attach(panel: &mut Panel, component: &mut LevelObjectData) {
    let at_point = component.attach.as_ref().is_some_and(|attach| !attach.point.is_empty());
    if panel.files.attach_points.is_empty() && !at_point {
        return;
    }
    panel.section("Attach", "attached to parent socket point bone empty follow", |ui, files| {
        let mut point = component.attach.as_ref().map_or_else(String::new, |attach| attach.point.clone());
        super::grid(ui, "component attach", |ui| {
            let hint = "A bone, an empty or a point added in the Model tab of what it's on: it moves with that one, its \
                Transform from there. Drag it onto another in Components to put it on that one";
            super::field(ui, "Attach Point", hint, &mut point, &String::new(), |ui, point| {
                let shown = if point.is_empty() { "None" } else { point.as_str() };
                egui::ComboBox::from_id_salt("component_attach_point").selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(point, String::new(), "None");
                    for name in &files.attach_points {
                        ui.selectable_value(point, name.clone(), name);
                    }
                });
            });
            let to = component.attach.as_ref().map_or_else(String::new, |attach| attach.to.clone());
            component.attach = match (to.is_empty(), point.is_empty()) {
                (true, true) => None,
                _ => Some(nos_engine::level::LevelAttach { to, point }),
            };
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nos_engine::{actor::ActorRegistry, level::{object_data, spawn_object}};

    use crate::ui::EditorState;

    /// Properties drawn for what's selected, `events` coming in, over several frames;
    /// gives what's written and where.
    fn draw(world: &mut World, ctx: &egui::Context, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 900.0));
        let input = egui::RawInput { events, screen_rect: Some(screen), ..default() };
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| super::super::details_tab(ui, world));
        });
        let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
            _ => None,
        };
        output.shapes.iter().filter_map(text).collect()
    }

    fn click(world: &mut World, ctx: &egui::Context, what: &str) {
        draw(world, ctx, vec![]);
        let drawn = draw(world, ctx, vec![]);
        let words = |text: &str| text.trim_matches(|c: char| !c.is_ascii() || c == ' ') == what;
        let at = drawn.iter().rev().find(|(text, _)| words(text)).unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center();
        draw(world, ctx, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            draw(world, ctx, vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
        }
        draw(world, ctx, vec![]);
    }

    /// A game's own component, for + Add on a component.
    #[derive(Component, Reflect, Default, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Wick {
        burns: bool,
    }

    /// + Add > Game Components with one of the object's components chosen puts the game's
    /// component on that one (its entity too), its section in that one's settings and not
    /// the object's; with the root chosen, on the object, as before.
    #[test]
    fn add_puts_a_game_component_on_the_component_chosen() {
        use nos_engine::game_state::GameStateAppExt;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>()
            .register_game_component::<Wick>();
        let world = app.world_mut();
        let mut lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty);
        lamp.add_component("Point Light");
        let object = spawn_object(world, &lamp);
        world.resource_mut::<EditorState>().selected.set([object]);
        world.resource_mut::<EditorState>().component = Some((object, "Point Light".into()));
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let data = |world: &World| object_data(world.entity(object)).unwrap();
        let shown = |world: &mut World, what: &str| draw(world, &ctx, vec![]).iter().any(|(text, _)| text == what);

        click(world, &ctx, "Add");
        assert!(shown(world, "GAME COMPONENTS"), "{:?}", draw(world, &ctx, vec![]));
        click(world, &ctx, "Wick");
        assert_eq!(data(world).components[0].game_components.keys().collect::<Vec<_>>(), ["Wick"], "on the light");
        assert!(data(world).game_components.is_empty(), "not on the object");
        let light = nos_engine::level::components::component_entities(world, object)[0];
        assert_eq!(world.get::<Wick>(light), Some(&Wick::default()), "on its entity");
        assert!(world.get::<Wick>(object).is_none());
        assert_eq!(world.resource::<EditorState>().component.as_ref().map(|(_, name)| name.as_str()), Some("Point Light"), "still chosen");
        assert!(shown(world, "WICK") && shown(world, "Burns"), "its section in the light's settings");

        click(world, &ctx, "Lamp  (root)");
        assert!(!shown(world, "WICK"), "not in the object's");
        click(world, &ctx, "Add");
        click(world, &ctx, "Wick");
        assert!(data(world).game_components.contains_key("Wick"), "on the object, its root chosen");
        assert!(world.get::<Wick>(object).is_some());
    }

    #[test]
    fn add_choose_and_remove_components_in_properties() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>();
        let world = app.world_mut();
        let object = spawn_object(world, &LevelObjectData::new("Fridge", Transform::from_xyz(2.0, 0.0, 0.0), ObjectKind::Empty));
        world.resource_mut::<EditorState>().selected.set([object]);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let chosen = |world: &World| world.resource::<EditorState>().component.clone().map(|(_, name)| name);
        let components = |world: &World| object_data(world.entity(object)).unwrap().components;

        click(world, &ctx, "Add");
        let drawn = draw(world, &ctx, vec![]);
        for kind in COMPONENT_KINDS {
            assert!(drawn.iter().any(|(text, _)| text == kind), "+ Add offers {kind}: {drawn:?}");
        }
        click(world, &ctx, "Point Light");
        assert_eq!(components(world).iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Point Light"]);
        assert_eq!(chosen(world).as_deref(), Some("Point Light"), "the new one chosen");
        let drawn = draw(world, &ctx, vec![]);
        assert!(drawn.iter().any(|(text, _)| text == "COMPONENT"), "its own settings: {drawn:?}");
        assert!(!drawn.iter().any(|(text, _)| text == "TAGS"), "not the object's");
        assert_eq!(object_data(world.entity(object)).unwrap().transform.translation, [2.0, 0.0, 0.0], "drawing changes nothing");

        // The object itself again, then the light's row, then its bin.
        click(world, &ctx, "Fridge  (root)");
        assert_eq!(chosen(world), None);
        assert!(draw(world, &ctx, vec![]).iter().any(|(text, _)| text == "TAGS"), "the object's settings");
        click(world, &ctx, "Point Light");
        assert_eq!(chosen(world).as_deref(), Some("Point Light"));
        let bin = draw(world, &ctx, vec![]).iter().rev().find(|(text, _)| text == icons::TRASH).map(|(_, rect)| rect.center());
        let bin = bin.expect("the chosen one's bin");
        draw(world, &ctx, vec![egui::Event::PointerMoved(bin)]);
        for pressed in [true, false] {
            draw(world, &ctx, vec![egui::Event::PointerButton { pos: bin, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
        }
        draw(world, &ctx, vec![]);
        assert!(components(world).is_empty());
        assert_eq!(chosen(world), None);
    }

    /// An animated model component's Animation > Animation States, as saved with it; none
    /// for a model that isn't animated; any model component its Affects Navigation.
    #[test]
    fn an_animated_model_component_shows_its_animation_states() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_asset::<bevy::gltf::Gltf>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>();
        let world = app.world_mut();
        let mut data = LevelObjectData::new("Man", Transform::IDENTITY, ObjectKind::Empty);
        for (name, animated) in [("Body", true), ("Hat", false)] {
            let mut model = ObjectComponentData::new("Model", name).unwrap();
            model.kind = ObjectKind::Model { path: format!("Meshes/{name}.glb"), animated, autoplay: None };
            model.animation_states = "Characters/Man.states.ron".into();
            data.components.push(model);
        }
        let object = spawn_object(world, &data);
        world.resource_mut::<EditorState>().selected.set([object]);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let has = |drawn: &[(String, egui::Rect)], text: &str| drawn.iter().any(|(t, _)| t == text);

        click(world, &ctx, "Body");
        let drawn = draw(world, &ctx, vec![]);
        assert!(has(&drawn, "ANIMATION") && has(&drawn, "Animation States"), "{drawn:?}");
        click(world, &ctx, "Hat");
        let drawn = draw(world, &ctx, vec![]);
        assert!(has(&drawn, "MODEL") && !has(&drawn, "Animation States"), "{drawn:?}");
        assert!(has(&drawn, "COLLISION") && has(&drawn, "Affects Navigation"), "a model component's: {drawn:?}");
        let kept = object_data(world.entity(object)).unwrap().components;
        assert!(kept.iter().all(|model| model.animation_states == "Characters/Man.states.ron"), "drawing changes nothing");
    }

    /// A game's component class, and an object's.
    #[derive(Component, Default, serde::Deserialize, serde::Serialize, nos_engine::actor::ClassFields)]
    #[serde(default)]
    struct Spinner {
        /// How fast.
        speed: f32,
    }
    impl nos_engine::actor::Actor for Spinner {
        const COMPONENT: bool = true;
    }
    #[derive(Component, Default, serde::Deserialize, serde::Serialize, nos_engine::actor::ClassFields)]
    #[serde(default)]
    struct Gate {
        open: bool,
    }
    impl nos_engine::actor::Actor for Gate {}

    /// + Add offers the game's component classes (not its object classes); one added
    /// is chosen, listed with its class, and shows its Game Class with its settings.
    #[test]
    fn add_offers_the_games_component_classes_with_their_settings() {
        use nos_engine::actor::ActorAppExt;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .add_actor::<Spinner>()
            .add_actor::<Gate>();
        let classes = app.world().resource::<ActorRegistry>();
        assert_eq!(component_classes(classes), ["Spinner"]);
        assert_eq!(super::super::offered_classes(classes, true).collect::<Vec<_>>(), ["Spinner"]);
        assert_eq!(super::super::offered_classes(classes, false).collect::<Vec<_>>(), ["Gate"], "an object's Class offers its own");
        let world = app.world_mut();
        let object = spawn_object(world, &LevelObjectData::new("Fan", Transform::IDENTITY, ObjectKind::Empty));
        world.resource_mut::<EditorState>().selected.set([object]);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());

        click(world, &ctx, "Add");
        let drawn = draw(world, &ctx, vec![]);
        let has = |drawn: &[(String, egui::Rect)], text: &str| drawn.iter().any(|(t, _)| t == text);
        assert!(has(&drawn, "GAME CLASSES") && has(&drawn, "Spinner") && !has(&drawn, "Gate"), "{drawn:?}");
        click(world, &ctx, "Spinner");
        let components = object_data(world.entity(object)).unwrap().components;
        assert_eq!(components.len(), 1);
        assert_eq!((components[0].name.as_str(), components[0].kind_name()), ("Spinner", "Empty"));
        assert_eq!(components[0].actor.as_ref().map(|a| a.class.as_str()), Some("Spinner"));
        assert_eq!(world.resource::<EditorState>().component.clone().map(|(_, name)| name).as_deref(), Some("Spinner"));
        let drawn = draw(world, &ctx, vec![]);
        assert!(has(&drawn, "GAME CLASS") && has(&drawn, "Speed"), "its class and settings: {drawn:?}");
        assert!(!has(&drawn, "TAGS"), "not the object's");
    }

    /// The list as a tree: each under what it's on, in the list's order; one on what
    /// isn't there, or in a loop, under the root.
    #[test]
    fn the_list_is_a_tree_of_what_each_is_on() {
        let on = |name: &str, to: Option<&str>| ObjectComponentData {
            attach: to.map(nos_engine::level::LevelAttach::to),
            ..ObjectComponentData::new("Sound", name).unwrap()
        };
        let list = [on("Lamp", Some("Arm")), on("Arm", None), on("Lost", Some("Nothing")), on("A", Some("B")), on("B", Some("A")), on("Bulb", Some("Lamp"))];
        assert_eq!(tree(&list), [(1, 1), (0, 2), (5, 3), (2, 1), (3, 1), (4, 1)]);
        assert!(is_on(&list, "Bulb", "Arm") && !is_on(&list, "Arm", "Bulb") && is_on(&list, "Arm", "Arm"));
        let mut list = list.to_vec();
        follow_rename(&mut list, "Arm", "Boom");
        assert_eq!(list[0].on_component(), Some("Boom"), "followed as it's renamed");
        assert_eq!(list[1].attach, None);
    }

    /// A component's row dragged onto another's puts it on that one, where it is (its
    /// transform from that one now), as Unreal's components tree; onto the root, back on
    /// the object; never onto one that's on it.
    #[test]
    fn a_row_dragged_onto_another_puts_it_on_that_one_where_it_is() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default(), TransformPlugin))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>();
        let mut lamp = LevelObjectData::new("Lamp", Transform::from_xyz(2.0, 0.0, 0.0), ObjectKind::Empty);
        lamp.add_component("Point Light");
        lamp.add_component("Sound");
        lamp.components[0].transform = (&Transform::from_xyz(0.0, 1.0, 0.0)).into();
        lamp.components[1].transform = (&Transform::from_xyz(0.0, 1.5, 0.0)).into();
        let world = app.world_mut();
        let lamp = spawn_object(world, &lamp);
        world.resource_mut::<EditorState>().selected.set([lamp]);
        app.update();
        let world = app.world_mut();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let components = |world: &World| object_data(world.entity(lamp)).unwrap().components;
        let drag = |world: &mut World, from: &str, to: &str| {
            draw(world, &ctx, vec![]);
            let drawn = draw(world, &ctx, vec![]);
            let at = |what: &str| drawn.iter().find(|(text, _)| text == what).unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center();
            let (from, to) = (at(from), at(to));
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: default() };
            draw(world, &ctx, vec![egui::Event::PointerMoved(from)]);
            draw(world, &ctx, vec![button(from, true)]);
            for step in [0.3, 0.7, 1.0] {
                draw(world, &ctx, vec![egui::Event::PointerMoved(from.lerp(to, step))]);
            }
            draw(world, &ctx, vec![button(to, false)]);
            draw(world, &ctx, vec![]);
        };
        drag(world, "Sound", "Point Light");
        let now = components(world);
        assert_eq!(now[1].attach, Some(nos_engine::level::LevelAttach::to("Point Light")));
        assert_eq!(now[1].transform.translation, [0.0, 0.5, 0.0], "where it was, from the light");
        drag(world, "Point Light", "Sound");
        assert_eq!(components(world)[0].attach, None, "not onto one that's on it");
        // As Properties shows the dragged one's own settings.
        world.resource_mut::<EditorState>().component = Some((lamp, "Sound".into()));
        drag(world, "Sound", "Lamp  (root)");
        let now = components(world);
        assert_eq!((now[1].attach.clone(), now[1].transform.translation), (None, [0.0, 1.5, 0.0]), "back on the object, where it was");
    }

    /// A component removed with what's on it: that one goes on what the removed one was
    /// on, where it is, as Unreal's components tree; undo brings both back as they were.
    #[test]
    fn whats_on_a_removed_component_goes_on_what_it_was_on_and_undo_brings_both_back() {
        use crate::history::{update_history, EditorHistory, HistoryRequest};
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default(), TransformPlugin))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>()
            .init_resource::<EditorHistory>()
            .init_resource::<nos_engine::level::CurrentLevel>()
            .init_resource::<nos_engine::prelude::ActiveSequence>()
            .init_resource::<nos_engine::prelude::NosEnvironment>()
            .init_resource::<nos_engine::bake::BakeCountdown>();
        let mut lamp = LevelObjectData::new("Lamp", Transform::from_xyz(2.0, 0.0, 0.0), ObjectKind::Empty);
        lamp.add_component("Point Light");
        lamp.add_component("Sound");
        lamp.add_component("Sound");
        let (arm, bell, clapper) = ("Arm".to_owned(), "Bell".to_owned(), "Clapper".to_owned());
        for (component, name) in lamp.components.iter_mut().zip([&arm, &bell, &clapper]) {
            component.name = name.clone();
        }
        lamp.components[0].transform = (&Transform::from_xyz(0.0, 1.0, 0.0).with_rotation(Quat::from_rotation_z(0.5))).into();
        lamp.components[1].transform = (&Transform::from_xyz(0.0, 0.5, 0.0)).into();
        lamp.components[1].attach = Some(nos_engine::level::LevelAttach::to(&arm));
        lamp.components[2].transform = (&Transform::from_xyz(0.2, 0.0, 0.0)).into();
        lamp.components[2].attach = Some(nos_engine::level::LevelAttach::to(&bell));
        let placed = lamp.clone();
        let world = app.world_mut();
        let lamp = spawn_object(world, &lamp);
        world.resource_mut::<EditorState>().selected.set([lamp]);
        app.update();
        let world = app.world_mut();
        update_history(world);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let named = |world: &World, name: &str| {
            let built = nos_engine::level::components::component_entities(world, lamp);
            built.into_iter().find(|e| world.get::<nos_engine::level::components::ObjectComponent>(*e).is_some_and(|c| c.name == name)).unwrap()
        };
        let at = |world: &World, name: &str| world.get::<GlobalTransform>(named(world, name)).unwrap().compute_transform();
        let was = at(world, &clapper);

        // The bell, on the arm and with the clapper on it, removed.
        click(world, &ctx, &bell);
        let bin = draw(world, &ctx, vec![]).iter().rev().find(|(text, _)| text == icons::TRASH).map(|(_, rect)| rect.center());
        let bin = bin.expect("the chosen one's bin");
        draw(world, &ctx, vec![egui::Event::PointerMoved(bin)]);
        for pressed in [true, false] {
            draw(world, &ctx, vec![egui::Event::PointerButton { pos: bin, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
        }
        let now = object_data(world.entity(lamp)).unwrap().components;
        assert_eq!(now.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), [arm.as_str(), clapper.as_str()]);
        assert_eq!(now[1].attach, Some(nos_engine::level::LevelAttach::to(&arm)), "on what the bell was on");
        app.update();
        let world = app.world_mut();
        let place = at(world, &clapper);
        assert!(place.translation.abs_diff_eq(was.translation, 1e-5) && place.rotation.abs_diff_eq(was.rotation, 1e-5), "where it was: {place:?}, {was:?}");
        update_history(world);

        world.resource_mut::<EditorHistory>().request = Some(HistoryRequest::Undo);
        update_history(world);
        assert_eq!(object_data(world.entity(lamp)).unwrap().components, placed.components, "both back as they were");
        app.update();
        let world = app.world_mut();
        let place = at(world, &clapper);
        assert!(place.translation.abs_diff_eq(was.translation, 1e-5), "on the bell again, where it was: {place:?}");
        assert_eq!(world.get::<ChildOf>(named(world, &clapper)).map(ChildOf::parent), Some(named(world, &bell)));
    }

    /// Something Static attached to a Movable object says so under Attach; on a Static
    /// one it doesn't.
    #[test]
    fn whats_static_on_something_movable_is_warned_of_under_attach() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default(), TransformPlugin))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>();
        let world = app.world_mut();
        let cart = spawn_object(world, &LevelObjectData::new("Cart", Transform::IDENTITY, ObjectKind::Empty));
        let book = LevelObjectData { attach: Some(nos_engine::level::LevelAttach::to("Cart")), ..LevelObjectData::new("Book", Transform::IDENTITY, ObjectKind::Empty).with_static() };
        let book = spawn_object(world, &book);
        app.update();
        let world = app.world_mut();
        let mut state = world.resource_mut::<EditorState>();
        state.selected.set([book]);
        state.details_search = "attach".into();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let says = |world: &mut World| {
            draw(world, &ctx, vec![]);
            draw(world, &ctx, vec![]).iter().any(|(text, _)| text.starts_with("Static on a Movable object"))
        };
        assert!(says(world));
        world.entity_mut(cart).insert(nos_engine::bake::StaticGeometry);
        assert!(!says(world), "on a Static one");
    }

    #[test]
    fn each_kind_has_its_icon() {
        assert!(COMPONENT_KINDS.iter().all(|kind| icon_of(kind) != icons::CUBE || *kind == "Model"));
    }

    /// A light component set to Baked on an object that moves says it lights as Dynamic.
    #[test]
    fn a_baked_light_on_a_movable_object_says_it_lights_as_dynamic() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<Scene>()
            .init_asset::<nos_engine::render::NosMaterial>()
            .init_resource::<EditorState>()
            .init_resource::<ActorRegistry>();
        let world = app.world_mut();
        let mut lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty).with_static();
        lamp.add_component("Point Light");
        let ObjectKind::PointLight { mode, .. } = &mut lamp.components[0].kind else { panic!() };
        assert_eq!(*mode, nos_engine::render::LightMobility::Baked, "on a Static object");
        let lamp = spawn_object(world, &lamp);
        let mut state = world.resource_mut::<EditorState>();
        state.selected.set([lamp]);
        state.component = Some((lamp, "Point Light".into()));
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let says = |world: &mut World| {
            draw(world, &ctx, vec![]);
            draw(world, &ctx, vec![]).iter().any(|(text, _)| text.starts_with("Lights as Dynamic"))
        };
        assert!(!says(world), "baked on a Static object");
        nos_engine::bake::clear_static(world, lamp);
        assert!(says(world), "on a Movable one");
    }
}
