//! Project Settings > Collision: the game's own object kinds, ray kinds and
//! collision filters (`project.ron`'s `collision`, the engine's
//! [`ProjectCollision`]), as Unreal 5.8's Project Settings > Collision (its
//! Object Channels, Trace Channels and Presets): each kind with the response the
//! filters that don't name it give it, each filter with its object kind and a
//! Block, Overlap or Ignore per kind of object and ray. The built-in ones are
//! listed first, greyed out, as Unreal shows its own beside a game's.
//! Properties' Collision Filter dropdown ([`filter_list`]) and the radio buttons
//! of a response ([`response_radios`]) are here too.
//!
//! Each change goes to the window's copy of the settings, which saves it
//! (`project_settings`).

use bevy_egui::egui;
use nos_engine::collision::{
    CollisionChannel, CollisionFilter, CollisionResponse, ProjectCollision, BUILT_IN_OBJECT_KINDS, BUILT_IN_RAY_KINDS, MOVABLE,
};

use crate::{
    asset_picker::{dropdown_button, dropdown_menu, open_if_asked, MISSING},
    project_input::unique_name,
    project_settings::{rows, setting, text_box},
    theme::{self, icons},
};

/// What each response does, for its radio button's hint.
pub fn response_hint(response: CollisionResponse) -> &'static str {
    match response {
        CollisionResponse::Ignore => "Passes through it unnoticed",
        CollisionResponse::Overlap => "Passes through it, but sets off volumes (on_overlap_begin)",
        CollisionResponse::Block => "Stopped by it; rays of that kind hit it",
    }
}

/// Ignore, Overlap and Block as radio buttons.
pub fn response_radios(ui: &mut egui::Ui, response: &mut CollisionResponse) {
    for choice in CollisionResponse::ALL {
        ui.radio_value(response, choice, choice.name()).on_hover_text(response_hint(choice));
    }
}

/// What a built-in kind is.
pub fn kind_hint(kind: &str) -> &'static str {
    match kind {
        "Static" => "What doesn't move (Mobility Static): the level's walls and floors.",
        "Movable" => "Other things that aren't characters or physics objects: doors, lifts, what code moves.",
        "Character" => "The player and other characters.",
        "Physics Object" => "What simulates physics.",
        "Sight" => "The rays game code casts (physics.cast_ray), and what sound through walls goes by.",
        "Camera" => "The third-person view's arm: what Blocks it holds the view in.",
        _ => "A kind of the game's own (Project Settings > Collision).",
    }
}

/// Whether `name` can be the name of something the names `taken` belong to
/// (its own left out): not empty, nor one of them, as the engine finds them:
/// spaces round it left out, capitals counting.
pub fn name_is_free(taken: &[String], name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && !taken.iter().any(|t| t.trim() == name)
}

/// Why a Name box kept its old name when `refused` was typed: `what` is
/// "kind" or "filter".
pub fn refused_name_hint(what: &str, refused: &str) -> String {
    match refused {
        "" => format!("A {what} needs a name: kept the old one."),
        taken => format!("That name is taken (\"{taken}\"): kept the old one."),
    }
}

/// Where the name a Name box refused is kept, to say why.
fn refused_id(list: &str, row: usize) -> egui::Id {
    egui::Id::new(("collision refused name", list, row))
}

/// Every kind's name, of objects and rays: one name is one kind.
fn kind_names(collision: &ProjectCollision) -> Vec<String> {
    let mut names = collision.object_kind_names();
    names.extend(collision.ray_kind_names());
    names
}

/// Adds an object kind (or a ray kind) that filters block unless they say
/// otherwise, named NewKind, NewKind2...
pub fn add_kind(collision: &mut ProjectCollision, ray: bool) {
    let mut taken = kind_names(collision);
    taken.extend(collision.object_kinds.iter().chain(&collision.ray_kinds).map(|k| k.name.clone()));
    let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
    let name = unique_name(if ray { "NewRay" } else { "NewKind" }, &taken);
    let kinds = if ray { &mut collision.ray_kinds } else { &mut collision.object_kinds };
    kinds.push(CollisionChannel { name, ..Default::default() });
}

/// Adds a filter of Movable things that blocks everything, named NewFilter,
/// NewFilter2...
pub fn add_filter(collision: &mut ProjectCollision) {
    let mut taken = collision.filter_names();
    taken.extend(collision.filters.iter().map(|f| f.name.clone()));
    taken.extend([CollisionFilter::DEFAULT.to_owned(), CollisionFilter::CUSTOM.to_owned()]);
    let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
    let name = unique_name("NewFilter", &taken);
    collision.filters.push(CollisionFilter::new(&name, MOVABLE));
}

/// A section's grey line saying what it's for.
fn about(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().color(theme::TEXT_DIM));
    ui.add_space(4.0);
}

/// A built-in one's title: its name and "built in".
fn built_in_title(icon: &str, name: &str) -> egui::text::LayoutJob {
    let mut title = egui::text::LayoutJob::default();
    let format = |colour| egui::TextFormat { font_id: theme::bold(12.5), color: colour, ..Default::default() };
    title.append(&format!("{icon}  {name}"), 0.0, format(theme::TEXT));
    title.append("built in", 8.0, egui::TextFormat { font_id: egui::FontId::proportional(11.0), color: theme::TEXT_DIM, ..Default::default() });
    title
}

/// A Name box with a bin beside it, for the `row`th of `list`. Gives the name
/// typed if it's free (`taken`: the others'), and whether the bin was clicked.
fn name_row(ui: &mut egui::Ui, list: &str, row: usize, name: &str, taken: &[String], what: &str, hint: &str) -> (Option<String>, bool) {
    let (mut renamed, mut remove) = (None, false);
    rows(ui, &format!("{list} name {row}"), |ui| {
        ui.label("Name").on_hover_text(hint);
        ui.horizontal(|ui| {
            let mut typed = name.to_owned();
            if text_box(ui, egui::Id::new((list, "name", row)), &mut typed, "Name", 220.0) {
                if name_is_free(taken, &typed) {
                    renamed = Some(typed.trim().to_owned());
                    ui.data_mut(|d| d.remove::<String>(refused_id(list, row)));
                } else {
                    ui.data_mut(|d| d.insert_temp(refused_id(list, row), typed.trim().to_owned()));
                }
            }
            remove = theme::icon_button(ui, icons::TRASH, &format!("Remove this {what}")).clicked();
        });
        ui.end_row();
        if let Some(refused) = ui.data(|d| d.get_temp::<String>(refused_id(list, row))) {
            ui.label("");
            ui.label(egui::RichText::new(refused_name_hint(what, &refused)).small().color(theme::WARNING));
            ui.end_row();
        }
    });
    (renamed, remove)
}

/// Names refused in a list from the `from`th row on belong to other rows now.
fn forget_refused(ui: &egui::Ui, list: &str, from: usize, to: usize) {
    ui.data_mut(|d| {
        for row in from..=to {
            d.remove::<String>(refused_id(list, row));
        }
    });
}

/// The Collision page: object kinds, ray kinds, then the filters, built-in ones
/// first in each.
pub fn collision_page(ui: &mut egui::Ui, collision: &mut ProjectCollision) {
    for ray in [false, true] {
        kinds_section(ui, collision, ray);
    }
    filters_section(ui, collision);
}

/// Object Kinds or Ray Kinds.
fn kinds_section(ui: &mut egui::Ui, collision: &mut ProjectCollision, ray: bool) {
    let (title, list, built_in) = match ray {
        false => ("Object Kinds", "object kinds", &BUILT_IN_OBJECT_KINDS[..]),
        true => ("Ray Kinds", "ray kinds", &BUILT_IN_RAY_KINDS[..]),
    };
    theme::section(ui, title, |ui| {
        about(ui, match ray {
            false => "What an object is to the filters of others. A filter blocks, overlaps or ignores each kind.",
            true => "What a ray is cast as (physics.cast_ray_of_kind). It hits what Blocks its kind.",
        });
        let (add, add_hint) = match ray {
            false => ("Add Kind", "A new kind of object, chosen by a filter's Kind"),
            true => ("Add Ray Kind", "A new kind of ray, for game code's rays"),
        };
        if ui.add(egui::Button::new(format!("{}  {add}", icons::PLUS))).on_hover_text(add_hint).clicked() {
            add_kind(collision, ray);
        }
        ui.add_space(4.0);
        for name in built_in {
            ui.label(built_in_title(icons::SHAPES, name)).on_hover_text(kind_hint(name));
        }
        let mut remove = None;
        let count = if ray { collision.ray_kinds.len() } else { collision.object_kinds.len() };
        for i in 0..count {
            let kinds = if ray { &collision.ray_kinds } else { &collision.object_kinds };
            let name = kinds[i].name.clone();
            let mut taken = kind_names(collision);
            taken.retain(|t| t != name.trim());
            let shown = if name.trim().is_empty() { "(no name)" } else { name.as_str() };
            let title = egui::RichText::new(format!("{}  {shown}", icons::SHAPES)).font(theme::bold(12.5));
            egui::CollapsingHeader::new(title).id_salt((list, i)).default_open(true).icon(theme::tree_arrow).show(ui, |ui| {
                let hint = "What filters and game code call it. Not the name of another kind of object or ray.";
                let (renamed, removed) = name_row(ui, list, i, &name, &taken, "kind", hint);
                let kinds = if ray { &mut collision.ray_kinds } else { &mut collision.object_kinds };
                if let Some(renamed) = renamed {
                    kinds[i].name = renamed;
                }
                if removed {
                    remove = Some(i);
                }
                rows(ui, &format!("{list} rows {i}"), |ui| {
                    let hint = "What the filters that don't name it do with it.";
                    setting(ui, "Default Response", hint, &mut kinds[i].default_response, &CollisionResponse::Block, response_radios);
                });
            });
        }
        if let Some(i) = remove {
            let kinds = if ray { &mut collision.ray_kinds } else { &mut collision.object_kinds };
            kinds.remove(i);
            forget_refused(ui, list, i, kinds.len());
        }
    });
}

/// Collision Filters.
fn filters_section(ui: &mut egui::Ui, collision: &mut ProjectCollision) {
    theme::section(ui, "Collision Filters", |ui| {
        about(ui, "What Properties > Collision and a volume choose: what it is (its kind) and what it blocks, overlaps or ignores.");
        if ui.add(egui::Button::new(format!("{}  Add Filter", icons::PLUS))).on_hover_text("A new filter, chosen by its name").clicked() {
            add_filter(collision);
        }
        ui.add_space(4.0);
        let project = collision.clone();
        for (i, mut filter) in CollisionFilter::built_in(&project).into_iter().enumerate() {
            let title = built_in_title(icons::FUNNEL, &filter.name);
            egui::CollapsingHeader::new(title).id_salt(("built-in filter", i)).default_open(false).icon(theme::tree_arrow).show(ui, |ui| {
                ui.add_enabled_ui(false, |ui| filter_rows(ui, &format!("built-in filter {i}"), &mut filter, &project))
                    .response
                    .on_disabled_hover_text("Built in: every game has it, as it is.");
            });
        }
        let mut remove = None;
        for i in 0..collision.filters.len() {
            let name = collision.filters[i].name.clone();
            let mut taken = collision.filter_names();
            taken.retain(|t| t != name.trim());
            taken.extend([CollisionFilter::DEFAULT.to_owned(), CollisionFilter::CUSTOM.to_owned()]);
            let shown = if name.trim().is_empty() { "(no name)" } else { name.as_str() };
            let title = egui::RichText::new(format!("{}  {shown}", icons::FUNNEL)).font(theme::bold(12.5));
            egui::CollapsingHeader::new(title).id_salt(("collision filter", i)).default_open(true).icon(theme::tree_arrow).show(ui, |ui| {
                let hint = "What Properties, volumes and game code call it: physics.set_collision_filter(object, \"Name\"). \
                            Not one another filter has.";
                let (renamed, removed) = name_row(ui, "filters", i, &name, &taken, "filter", hint);
                if let Some(renamed) = renamed {
                    collision.filters[i].name = renamed;
                }
                if removed {
                    remove = Some(i);
                }
                filter_rows(ui, &format!("collision filter {i}"), &mut collision.filters[i], &project);
            });
        }
        if let Some(i) = remove {
            collision.filters.remove(i);
            forget_refused(ui, "filters", i, collision.filters.len());
        }
    });
}

/// A filter's Kind, then a row per object kind and ray kind with Ignore,
/// Overlap and Block, each with an arrow back to that kind's default response.
fn filter_rows(ui: &mut egui::Ui, id: &str, filter: &mut CollisionFilter, collision: &ProjectCollision) {
    rows(ui, &format!("{id} kind"), |ui| {
        let hint = "What things using this filter are, to the filters of others";
        let mut kind = filter.kind.clone();
        setting(ui, "Kind", hint, &mut kind, &MOVABLE.to_owned(), |ui, kind| kind_list(ui, &format!("{id} kind list"), kind, &collision.object_kind_names()));
        filter.kind = kind;
    });
    for (group, kinds) in [("Objects", collision.object_kind_names()), ("Rays", collision.ray_kind_names())] {
        ui.label(egui::RichText::new(group).small().color(theme::TEXT_DIM));
        rows(ui, &format!("{id} {group}"), |ui| {
            for kind in &kinds {
                let default = collision.default_response(kind);
                let mut response = filter.response_to(kind, collision);
                setting(ui, kind, kind_hint(kind), &mut response, &default, response_radios);
                set_response(filter, kind, response, default);
            }
        });
    }
}

/// Sets what `filter` does with `kind`, written only if it isn't the kind's
/// `default`.
pub fn set_response(filter: &mut CollisionFilter, kind: &str, response: CollisionResponse, default: CollisionResponse) {
    if response == default {
        filter.responses.remove(kind);
    } else if filter.responses.get(kind) != Some(&response) {
        filter.responses.insert(kind.to_owned(), response);
    }
}

/// Width of the Kind and Collision Filter dropdowns.
const LIST_WIDTH: f32 = 160.0;

/// A dropdown of the object kinds, the chosen one's radio button on; a name
/// there's no kind of in the warning colour (it's Movable).
pub fn kind_list(ui: &mut egui::Ui, id: &str, chosen: &mut String, kinds: &[String]) {
    let popup = ui.make_persistent_id(id);
    let known = kinds.iter().any(|k| k == chosen.trim());
    let colour = if known { theme::TEXT } else { MISSING };
    let button = dropdown_button(ui, popup, chosen.trim(), colour, LIST_WIDTH);
    let button = if known { button } else { button.on_hover_text("No object kind of that name: it's Movable") };
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(LIST_WIDTH);
        for kind in kinds {
            if ui.radio(kind == chosen.trim(), kind.as_str()).on_hover_text(kind_hint(kind)).clicked() {
                *chosen = kind.clone();
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
}

/// A Collision Filter dropdown: the `filters` (the built-in ones, then the
/// project's), the chosen one's radio button on; for an object (`default` is the
/// filter it has by default, "Solid"...) Default first and Custom last too, an
/// empty choice being Default; for a volume an empty one is Overlap All Movable.
/// A name there's no filter of shows in the warning colour. `--properties-picker
/// "<id>"` opens it.
pub fn filter_list(ui: &mut egui::Ui, id: &str, chosen: &mut String, filters: &[String], default: Option<&str>) {
    let popup = ui.make_persistent_id(id);
    open_if_asked(ui, id, popup);
    let name = match (chosen.trim(), default) {
        ("", Some(_)) => CollisionFilter::DEFAULT.to_owned(),
        ("", None) => CollisionFilter::OVERLAP_ALL_MOVABLE.to_owned(),
        (name, _) => name.to_owned(),
    };
    let own = default.is_some() && matches!(name.as_str(), CollisionFilter::DEFAULT | CollisionFilter::CUSTOM);
    let known = own || filters.iter().any(|f| *f == name);
    let (colour, hint) = match (known, default) {
        (true, Some(default)) if name == CollisionFilter::DEFAULT => (theme::TEXT, format!("As {default}: the one for what it is")),
        (true, _) => (theme::TEXT, String::new()),
        (false, Some(default)) => (MISSING, format!("No collision filter called \"{name}\" in Project Settings > Collision: collides as {default}")),
        (false, None) => (MISSING, format!("No collision filter called \"{name}\" in Project Settings > Collision: overlaps all movable things")),
    };
    let button = dropdown_button(ui, popup, &name, colour, LIST_WIDTH);
    let button = if hint.is_empty() { button } else { button.on_hover_text(hint) };
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(LIST_WIDTH);
        let mut choices: Vec<(&str, String)> = Vec::new();
        if let Some(default) = default {
            choices.push((CollisionFilter::DEFAULT, format!("As {default}: the one for what it is (its Mobility, physics)")));
        }
        choices.extend(filters.iter().map(|f| (f.as_str(), String::new())));
        if default.is_some() {
            choices.push((CollisionFilter::CUSTOM, "Its own kind and responses, set here".to_owned()));
        }
        for (choice, hint) in choices {
            let radio = ui.radio(choice == name, choice);
            let radio = if hint.is_empty() { radio } else { radio.on_hover_text(hint) };
            if radio.clicked() {
                *chosen = if choice == CollisionFilter::DEFAULT { String::new() } else { choice.to_owned() };
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nos_engine::collision::{CHARACTER, STATIC};

    fn collision(names: &[&str]) -> ProjectCollision {
        ProjectCollision { filters: names.iter().map(|n| CollisionFilter::new(n, MOVABLE)).collect(), ..Default::default() }
    }

    #[test]
    fn new_kinds_and_filters_get_a_free_name() {
        let mut project = collision(&["NewFilter"]);
        add_filter(&mut project);
        add_filter(&mut project);
        let names: Vec<&str> = project.filters.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["NewFilter", "NewFilter2", "NewFilter3"]);
        assert!(project.filters[1].responses.is_empty() && project.filters[1].kind == MOVABLE, "blocks everything at first");
        add_kind(&mut project, false);
        add_kind(&mut project, false);
        add_kind(&mut project, true);
        let kinds: Vec<&str> = project.object_kinds.iter().map(|k| k.name.as_str()).collect();
        assert_eq!((kinds, project.ray_kinds[0].name.as_str()), (vec!["NewKind", "NewKind2"], "NewRay"));
        assert_eq!(project.ray_kinds[0].default_response, CollisionResponse::Block);
    }

    #[test]
    fn a_name_cant_be_one_that_is_taken() {
        let taken = vec!["Pushable".to_owned(), "Props".to_owned()];
        assert!(name_is_free(&taken, "Pickups"));
        assert!(!name_is_free(&taken, " Props "), "another's");
        assert!(name_is_free(&taken, "props"), "capitals count, as the engine finds them");
        assert!(!name_is_free(&taken, "  "), "empty");
        assert_eq!(refused_name_hint("filter", ""), "A filter needs a name: kept the old one.");
        assert_eq!(refused_name_hint("kind", "Static"), "That name is taken (\"Static\"): kept the old one.");
    }

    #[test]
    fn a_response_is_written_only_when_it_isnt_the_kinds_default() {
        let mut filter = CollisionFilter::new("Ghost", STATIC);
        set_response(&mut filter, CHARACTER, CollisionResponse::Overlap, CollisionResponse::Block);
        assert_eq!(filter.responses.get(CHARACTER), Some(&CollisionResponse::Overlap));
        set_response(&mut filter, CHARACTER, CollisionResponse::Block, CollisionResponse::Block);
        assert!(filter.responses.is_empty());
    }

    /// The texts drawn by `add` once in a headless egui.
    fn texts(mut add: impl FnMut(&mut egui::Ui)) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| add(ui));
                });
            });
            texts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        texts
    }

    #[test]
    fn the_page_lists_built_in_kinds_and_filters_then_the_games() {
        let mut project = collision(&["Pushable"]);
        project.filters[0] = CollisionFilter::new("Pushable", MOVABLE).with(STATIC, CollisionResponse::Ignore);
        project.object_kinds.push(CollisionChannel { name: "Enemy".into(), default_response: CollisionResponse::Ignore });
        let before = project.clone();
        let shown = texts(|ui| collision_page(ui, &mut project));
        for text in ["OBJECT KINDS", "RAY KINDS", "COLLISION FILTERS", "Add Kind", "Add Ray Kind", "Add Filter", "Static", "Sight", "Enemy", "Default Response", "No Collision", "Overlap Characters", "Pushable", "Name", "Kind", "Ignore", "Overlap", "Block"] {
            assert!(shown.iter().any(|t| t.contains(text)), "{text} in {shown:?}");
        }
        let at = |name: &str| shown.iter().position(|t| t.contains(name)).unwrap();
        assert!(at("No Collision") < at("Overlap Characters") && at("Overlap Characters") < at("Pushable"), "built in first: {shown:?}");
        assert_eq!(project, before, "drawing changes nothing");
    }

    #[test]
    fn a_refused_name_says_why_under_its_box() {
        let mut project = collision(&["Pushable", "Props"]);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        ctx.data_mut(|d| d.insert_temp(refused_id("filters", 1), "Pushable".to_owned()));
        let mut shown = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| collision_page(ui, &mut project));
                });
            });
            shown = output.shapes.iter().filter_map(|c| match &c.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            }).collect::<Vec<_>>();
        }
        assert!(shown.iter().any(|t| t == "That name is taken (\"Pushable\"): kept the old one."), "{shown:?}");
        assert_eq!(project.filters[1].name, "Props");
    }

    #[test]
    fn the_filter_list_shows_the_chosen_filter_or_a_missing_one() {
        let filters = ProjectCollision::default().filter_names();
        let shows = |chosen: &str, default: Option<&str>, text: &str| {
            let mut chosen = chosen.to_owned();
            let before = chosen.clone();
            let found = texts(|ui| filter_list(ui, "filter", &mut chosen, &filters, default)).iter().any(|t| t == text);
            assert_eq!(chosen, before, "drawing changes nothing");
            found
        };
        assert!(shows("Overlap Characters", None, "Overlap Characters"));
        assert!(shows("", None, "Overlap All Movable"), "a volume's empty one");
        assert!(shows("", Some("Solid"), "Default"), "an object's empty one");
        assert!(shows("Custom", Some("Solid"), "Custom"));
        assert!(shows("Ghosts", Some("Solid"), "Ghosts"));
    }
}
