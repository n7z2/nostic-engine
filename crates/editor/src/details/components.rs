//! Properties' Components list, at the top as Unreal's Details has it: the object
//! itself (its root) and under it what it holds (a model, a light, a sound,
//! particles, a collision volume), with **+ Add** to add one. Choosing a component
//! shows its own settings below instead of the object's; changing them changes the
//! object's data (`LevelObjectData::components`), so they're saved, undone and kept
//! in prefabs with it. + Add also offers the game's component classes (C++
//! `nos::Component`): a component with that class on it, whose settings show in its
//! Game Class section, as Unreal's Add Component lists a project's own.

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

/// The game's component classes, by name, for + Add.
pub(crate) fn component_classes(classes: &ActorRegistry) -> Vec<String> {
    classes.0.iter().filter(|(_, class)| class.component).map(|(name, _)| name.clone()).collect()
}

/// The list: + Add, then (once it has some) the object as its root and each component
/// under it. `chosen` is the component whose settings show (`None`: the object's); a
/// click chooses another, the bin on a row takes it away. An object without any shows
/// only the title and + Add, to keep its settings in sight. Several objects selected
/// show only the main one's settings: the list is for one. + Add offers the kinds,
/// then the game's component `classes`.
pub(crate) fn list(ui: &mut egui::Ui, object: &mut LevelObjectData, chosen: &mut Option<String>, enabled: bool, classes: &[String]) {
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
                .on_hover_text("Add a component: a model, a light, a sound, particles, a collision volume or one of the game's component classes, with its own place")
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
        if row(ui, (icon, colour), &root, kind_name(&object.kind), chosen.is_none(), 0.0).0.clicked() {
            *chosen = None;
        }
        let mut gone = None;
        for (i, component) in object.components.iter().enumerate() {
            let selected = chosen.as_deref() == Some(component.name.as_str());
            let (response, bin) = row(ui, look_of(component), &component.name, kind_label(component), selected, 16.0);
            if response.clicked() {
                *chosen = Some(component.name.clone());
            }
            if bin && enabled {
                gone = Some(i);
            }
        }
        if let Some(i) = gone {
            let removed = object.components.remove(i);
            if chosen.as_deref() == Some(removed.name.as_str()) {
                *chosen = None;
            }
        }
    });
    ui.add_space(4.0);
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
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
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
/// its place from the object, its kind's, and its class (the game's component
/// classes, `classes`). `of_static`: its object is Static (a light baked on one that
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
