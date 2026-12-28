//! Details' view options, as Unreal 5.8's: the settings button (a gear) at the
//! right of the search box opens a dropdown of check boxes; here **Show Only
//! Modified Properties** (Unreal's "Displays only properties which have been
//! changed from their default"). With it on, a row is drawn only where its
//! value differs from its default (where its reset arrow shows), and a
//! section's title only where one of its rows is; a section without rows
//! (Animation's buttons) always shows.
//!
//! And **favourites**, as Unreal's: a row's star (left of its name) or its
//! right-click menu (Add to Favorites / Remove from Favorites) makes it a
//! favourite; a Favorites section at the top of Details shows the favourite
//! rows, which stay in their own sections too. A favourite is kept by its
//! section and name (a class's fields by their class), so it shows for every
//! object with that row. Both options are the user's, kept in the editor's own
//! folder (`.editor/DetailsView.ron`), never in the level.
//!
//! [`begin`] and [`end`] go around the drawing of Details' sections; each row
//! asks [`shows_row`] before it draws itself, and each section asks
//! [`section_shows`] before its title. A section is first run unseen, its rows
//! only counted, to know whether any of them shows. A row that was shown stays
//! while something is dragged or typed into, or a colour is being picked, so a
//! value dragged, typed or picked through its default doesn't vanish under the
//! mouse (a colour picker whose row isn't drawn would end as Cancel); it goes
//! when that ends, as one reset to its default does at once. The Favorites
//! section runs every section again between [`favourites_pass`] on and off,
//! where only favourite rows show (no notes or presets: [`shows_extras`]), and
//! a widget with an id of its own (a colour swatch, an array) takes it through
//! [`scoped`], so the two copies of a row don't share one.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use bevy::prelude::*;
use bevy_egui::egui;
use serde::{Deserialize, Serialize};

use crate::theme::{self, icons};

/// A favourite row of Details: the section it's in (for a class's fields, the
/// class: [`class_group`]) and the row's name as shown.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Favourite {
    pub section: String,
    pub name: String,
}

impl Favourite {
    pub fn new(section: &str, name: &str) -> Self {
        Self { section: section.to_owned(), name: name.to_owned() }
    }

    /// Under its section's and row's names since rule 15.
    fn renamed(self) -> Self {
        let section = match self.section.strip_prefix(OLD_CLASS_GROUP) {
            Some(class) => class_group(class),
            None => RENAMED.iter().find(|(old, _)| *old == self.section).map_or(self.section, |(_, new)| (*new).to_owned()),
        };
        let name = RENAMED_ROWS
            .iter()
            .find(|(of, old, _)| *of == section && *old == self.name)
            .map_or(self.name, |(_, _, new)| (*new).to_owned());
        Self { section, name }
    }
}

/// The Pinned section's title (Unreal's Favorites).
pub const PINNED: &str = "Pinned";

/// The view option showing only rows that differ from their defaults (Unreal's
/// Show Only Modified Properties).
pub const ONLY_CHANGED: &str = "Only Changed Settings";

/// Sections and rows renamed by rule 15 (old name, new name), so a row pinned
/// before still is. (The old names are only read here: `// old name`.)
const RENAMED: [(&str, &str); 4] = [
    ("Post Process", "Screen Effects"),                  // old name
    ("Post Process Volume Settings", "Effect Volume"),   // old name
    ("Brush Settings", "Box"),                           // old name
    ("Actor class", "Game Class"),                       // old name
];

/// How [`class_group`] began before rule 15.
const OLD_CLASS_GROUP: &str = "Actor class > "; // old name

/// Rows renamed by rule 15, by their section's new name.
const RENAMED_ROWS: [(&str, &str, &str); 8] = [
    ("Screen Effects", "Post Process Materials", "Effects"),        // old name
    ("Effect Volume", "Infinite Extent (Unbound)", "Everywhere"),   // old name
    ("Collision Volume", "Box Extent", "Half Size"),                // old name
    ("Collision Volume", "Sphere Radius", "Radius"),                // old name
    ("Collision Volume", "Capsule Half Height", "Half Height"),     // old name
    ("Collision Volume", "Capsule Radius", "Radius"),               // old name
    ("Collision Volume", "Collision Presets", "Collision Filter"),  // old name
    ("Collision Volume", "Triggered By", "Collision Filter"),       // old name
];

/// Properties' view options, the user's own (Unreal keeps them in its per-user
/// editor settings): Only Changed Settings and the pinned rows (Unreal's
/// Show Only Modified Properties and favourites).
#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetailsViewOptions {
    pub only_modified: bool,
    pub favourites: BTreeSet<Favourite>,
}

impl DetailsViewOptions {
    fn file() -> PathBuf {
        crate::ui::editor_dir().join("DetailsView.ron")
    }

    /// The user's options (the defaults in a screenshot run, which keeps nothing).
    pub fn load() -> Self {
        if crate::layout::is_screenshot_run() {
            return Self::default();
        }
        std::fs::read_to_string(Self::file()).ok().and_then(|text| Self::from_ron(&text)).unwrap_or_default()
    }

    /// The options written in `text`, with rows pinned under the sections' and
    /// rows' old names (before rule 15) under their new ones.
    pub fn from_ron(text: &str) -> Option<Self> {
        let mut options: Self = ron::from_str(text).ok()?;
        options.favourites = options.favourites.into_iter().map(Favourite::renamed).collect();
        Some(options)
    }
}

/// Writes Details' view options when they change (not in screenshot runs).
pub fn save_options(options: Res<DetailsViewOptions>) {
    if !options.is_changed() || options.is_added() || crate::layout::is_screenshot_run() {
        return;
    }
    let Ok(text) = ron::ser::to_string_pretty(&*options, default()) else { return };
    let _ = std::fs::create_dir_all(crate::ui::editor_dir());
    if let Err(e) = std::fs::write(DetailsViewOptions::file(), text) {
        warn!("Can't keep Properties' view options: {e}");
    }
}

/// The section key of a class's fields: favourites of a class's fields are the
/// class's, as Unreal keeps them per class.
pub fn class_group(class: &str) -> String {
    format!("Game Class > {class}")
}

/// The section key of a game component's fields: pinned for every object with that
/// component, apart from an engine section of the same name.
pub fn game_component_group(component: &str) -> String {
    format!("Game Component > {component}")
}

/// The section key of a data asset's fields: pinned for every one of its kind.
pub fn data_group(kind: &str) -> String {
    format!("Data > {kind}")
}

/// Kept in egui's memory between frames.
#[derive(Clone, Default)]
struct Filter {
    /// Between [`begin`] and [`end`]: Details' sections are being drawn.
    active: bool,
    /// Show Only Modified Properties, while Details' sections are drawn.
    on: bool,
    /// The favourite rows.
    favourites: BTreeSet<Favourite>,
    /// The Favorites section is being drawn: only favourite rows show.
    favourites_pass: bool,
    /// The section being drawn (or the class whose fields are: [`set_group`]).
    section: String,
    /// While a section is run unseen: how many of its rows would show, and how
    /// many it has.
    counting: Option<(usize, usize)>,
    /// The rows shown this frame and the last, as (section, name).
    shown: HashSet<(String, String)>,
    shown_before: HashSet<(String, String)>,
    /// The panel being drawn, and what each other showed when it was drawn last.
    panel: &'static str,
    shown_in: HashMap<&'static str, HashSet<(String, String)>>,
}

const STATE: &str = "properties view filter";

fn with<R>(ctx: &egui::Context, f: impl FnOnce(&mut Filter) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Filter>(egui::Id::new(STATE))))
}

/// Before Details' sections are drawn: whether only rows that differ from
/// their default show, and which rows are favourites.
#[cfg(test)]
pub fn begin(ctx: &egui::Context, options: &DetailsViewOptions) {
    begin_in(ctx, "", options);
}

/// [`begin`] for another `panel` with such sections ("" is Properties), which may
/// be drawn in the same frame.
pub fn begin_in(ctx: &egui::Context, panel: &'static str, options: &DetailsViewOptions) {
    with(ctx, |f| {
        f.panel = panel;
        f.active = true;
        f.on = options.only_modified;
        f.favourites.clone_from(&options.favourites);
        f.favourites_pass = false;
        f.shown.clear();
        f.shown_before = f.shown_in.remove(panel).unwrap_or_default();
        f.section.clear();
        f.counting = None;
    });
}

/// After Details' sections: every row shows again (World Settings, a model's
/// part), and favourites added or removed meanwhile go into `options`.
pub fn end(ctx: &egui::Context, options: &mut DetailsViewOptions) {
    with(ctx, |f| {
        f.active = false;
        f.on = false;
        f.favourites_pass = false;
        f.counting = None;
        let shown = std::mem::take(&mut f.shown);
        f.shown_in.insert(f.panel, shown);
        options.favourites.clone_from(&f.favourites);
    });
}

/// Whether any row is a favourite.
pub fn has_favourites(ctx: &egui::Context) -> bool {
    with(ctx, |f| !f.favourites.is_empty())
}

/// While `on`, the Favorites section is drawn: only favourite rows show, and
/// widgets with ids of their own take other ones ([`scoped`]).
pub fn favourites_pass(ctx: &egui::Context, on: bool) {
    with(ctx, |f| f.favourites_pass = on);
}

/// `id` for a widget of a row (a colour swatch, an array), told apart in the
/// Favorites section from the same row in its own section.
pub fn scoped(ctx: &egui::Context, id: egui::Id) -> egui::Id {
    if with(ctx, |f| f.favourites_pass) {
        id.with("details favorites")
    } else {
        id
    }
}

/// Whether what isn't a row (a section's notes, presets, buttons) is drawn:
/// not in the Favorites section, which only has rows.
pub fn shows_extras(ui: &egui::Ui) -> bool {
    !with(ui.ctx(), |f| f.favourites_pass)
}

/// The rows after this are a class's fields, kept as `group`
/// ([`class_group`]) rather than by the section's title.
pub fn set_group(ctx: &egui::Context, group: &str) {
    with(ctx, |f| f.section = group.to_owned());
}

/// Whether the row `name` of the section being drawn is a favourite; `None`
/// outside Details' sections (World Settings), where rows have no favourites.
pub fn favourite_of(ctx: &egui::Context, name: &str) -> Option<bool> {
    with(ctx, |f| f.active.then(|| f.favourites.contains(&Favourite::new(&f.section, name))))
}

/// Makes the row `name` of the section being drawn a favourite, or no longer
/// one.
pub fn toggle_favourite(ctx: &egui::Context, name: &str) {
    with(ctx, |f| {
        let favourite = Favourite::new(&f.section, name);
        if !f.favourites.remove(&favourite) {
            f.favourites.insert(favourite);
        }
    });
    ctx.request_repaint();
}

/// Whether the section `title` is drawn: always, unless only modified rows
/// show; then only if one of its rows would, or it has none (its buttons
/// aren't settings), found by running `rows` unseen (nothing in it can be
/// clicked; its rows are only counted). In the Favorites section, only if one
/// of its favourite rows would.
pub fn section_shows(ui: &mut egui::Ui, title: &str, rows: impl FnOnce(&mut egui::Ui)) -> bool {
    let (on, favourites) = with(ui.ctx(), |f| {
        f.section = title.to_owned();
        (f.on, f.favourites_pass)
    });
    if !on && !favourites {
        return true;
    }
    with(ui.ctx(), |f| f.counting = Some((0, 0)));
    let mut unseen = ui.new_child(egui::UiBuilder::new().id_salt(("details count", title)).invisible());
    rows(&mut unseen);
    // Its class's fields counted as theirs: the section's own rows are next.
    let counted = with(ui.ctx(), |f| {
        f.section = title.to_owned();
        f.counting.take()
    });
    counted.is_some_and(|(shown, rows)| shown > 0 || (rows == 0 && !favourites))
}

/// Whether only some rows show now: changed ones (Show Only Changed), or the
/// pinned.
pub fn picks_rows(ui: &egui::Ui) -> bool {
    with(ui.ctx(), |f| f.on || f.favourites_pass)
}

/// Whether the row `name` is drawn, `modified` saying if its value differs
/// from its default (a row without a default counts as modified). While a
/// section is counted ([`section_shows`]) this counts it and gives false.
pub fn shows_row(ui: &egui::Ui, name: &str, modified: bool) -> bool {
    let ctx = ui.ctx();
    // Dragged, typed into or a colour being picked: a row stays until that ends.
    let busy = ctx.dragged_id().is_some() || ctx.memory(|m| m.focused().is_some()) || crate::colour_picker::is_open(ctx);
    with(ctx, |f| {
        if !f.on && !f.favourites_pass {
            return true;
        }
        let key = (f.section.clone(), name.to_owned());
        let modified = !f.on || modified || (busy && f.shown_before.contains(&key));
        let favourite = !f.favourites_pass || f.favourites.contains(&Favourite::new(&f.section, name));
        let shows = modified && favourite;
        if let Some((count, rows)) = &mut f.counting {
            *count += shows as usize;
            *rows += 1;
            return false;
        }
        if shows {
            f.shown.insert(key);
        }
        shows
    })
}

/// Opens the settings dropdown, as a click on its button would, until a click
/// elsewhere (screenshots, `--properties-settings`).
pub fn open_settings(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(forced_id(), true));
}

fn forced_id() -> egui::Id {
    egui::Id::new("details settings forced")
}

/// The settings button at the right of Details' search box, as Unreal's
/// (`Icons.Settings`), and its dropdown.
pub fn settings_button(ui: &mut egui::Ui, only_modified: &mut bool) {
    let icon = egui::RichText::new(icons::GEAR_SIX).size(16.0);
    let button = ui.menu_button(icon, |ui| {
        if options(ui, only_modified) {
            ui.close_menu();
        }
    });
    let button = button.response.on_hover_text("View Options");
    let forced = ui.data(|d| d.get_temp::<bool>(forced_id())).unwrap_or(false);
    if forced {
        // Under the button, kept on the panel.
        let shown = egui::Area::new(egui::Id::new("forced_details_settings"))
            .kind(egui::UiKind::Menu)
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(button.rect.right_bottom() + egui::vec2(0.0, 2.0))
            .show(ui.ctx(), |ui| egui::Frame::menu(ui.style()).show(ui, |ui| options(ui, only_modified)).inner);
        let clicked_away = ui.input(|i| i.pointer.any_pressed()) && !shown.response.hovered();
        if shown.inner || clicked_away {
            ui.data_mut(|d| d.remove::<bool>(forced_id()));
        }
    }
}

/// The dropdown's check boxes. Gives true if one was clicked (the menu closes,
/// as Unreal's).
fn options(ui: &mut egui::Ui, only_modified: &mut bool) -> bool {
    theme::menu_style(ui.style_mut());
    ui.set_min_width(230.0);
    ui.checkbox(only_modified, ONLY_CHANGED)
        .on_hover_text("Show only the settings that differ from their defaults")
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One frame of `draw` inside [`begin`] and [`end`].
    fn frame(ctx: &egui::Context, only_modified: bool, events: Vec<egui::Event>, draw: impl FnMut(&mut egui::Ui)) {
        let mut options = DetailsViewOptions { only_modified, ..default() };
        frame_with(ctx, &mut options, events, draw);
    }

    /// One frame of `draw` inside [`begin`] and [`end`], with `options`.
    fn frame_with(ctx: &egui::Context, options: &mut DetailsViewOptions, events: Vec<egui::Event>, mut draw: impl FnMut(&mut egui::Ui)) {
        let _ = ctx.run(egui::RawInput { events, ..Default::default() }, |ctx| {
            begin(ctx, options);
            egui::CentralPanel::default().show(ctx, |ui| draw(ui));
            end(ctx, options);
        });
    }

    #[test]
    fn only_modified_rows_show_and_only_sections_with_one() {
        let ctx = egui::Context::default();
        let mut seen = Vec::new();
        // Off: everything shows.
        frame(&ctx, false, vec![], |ui| {
            assert!(section_shows(ui, "Light", |_| panic!("not counted while it's off")));
            seen.push(shows_row(ui, "Brightness", false));
            seen.push(shows_row(ui, "Reach", true));
        });
        assert_eq!(seen, [true, true]);

        seen.clear();
        frame(&ctx, true, vec![], |ui| {
            // Counted unseen: the rows give false, the section knows how many show.
            let mut counted = Vec::new();
            assert!(section_shows(ui, "Light", |ui| {
                counted.push(shows_row(ui, "Brightness", false));
                counted.push(shows_row(ui, "Reach", true));
            }));
            assert_eq!(counted, [false, false]);
            assert!(!section_shows(ui, "Rendering", |ui| {
                shows_row(ui, "Hidden in game", false);
            }));
            assert!(section_shows(ui, "Animation", |_| {}), "no rows: only buttons, shown");
            // Drawn: only the modified row.
            assert!(section_shows(ui, "Light", |ui| {
                shows_row(ui, "Reach", true);
            }));
            seen.push(shows_row(ui, "Brightness", false));
            seen.push(shows_row(ui, "Reach", true));
        });
        assert_eq!(seen, [false, true]);

        // After `end`, rows elsewhere (World Settings) show.
        let mut after = false;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| after = shows_row(ui, "Fog", false));
        });
        assert!(after);
    }

    #[test]
    fn a_shown_row_stays_while_it_is_typed_into_and_goes_after() {
        let ctx = egui::Context::default();
        let typing = egui::Id::new("a box");
        // A frame with a text box, focused or not, and the row.
        let row = |focused: bool, modified: bool| {
            let mut shows = false;
            frame(&ctx, true, vec![], |ui| {
                let mut text = String::new();
                ui.add(egui::TextEdit::singleline(&mut text).id(typing));
                if focused {
                    ui.memory_mut(|m| m.request_focus(typing));
                } else {
                    ui.memory_mut(|m| m.surrender_focus(typing));
                }
                section_shows(ui, "Light", |_| {});
                shows = shows_row(ui, "Reach", modified);
            });
            shows
        };
        let mut seen = vec![row(false, true)];
        // Typed back to its default while the box has focus: still there.
        seen.extend([row(true, false), row(true, false)]);
        // The box left: gone.
        seen.extend([row(false, false), row(false, false)]);
        // Never shown since: not kept by typing.
        seen.push(row(true, false));
        assert_eq!(seen, [true, true, true, false, false, false]);
    }

    #[test]
    fn a_shown_colour_row_stays_while_its_colour_is_picked() {
        use crate::colour_picker::{self, ColourPick};
        let ctx = egui::Context::default();
        let row = |modified: bool| {
            let mut shows = false;
            frame(&ctx, true, vec![], |ui| {
                section_shows(ui, "Light", |_| {});
                shows = shows_row(ui, "Colour", modified);
            });
            shows
        };
        let mut seen = vec![row(true)];
        // Picked back to its default (Hex FFFFFF and Enter: no box has
        // the focus any more), the picker still open: the row and its swatch
        // stay, so the picker doesn't end as Cancel.
        let pick = ColourPick::new(egui::Id::new("light_colour"), &[1.0, 0.85, 0.6], false, egui::Pos2::ZERO);
        colour_picker::store(&ctx, Some(pick));
        seen.extend([row(false), row(false)]);
        // OK or Cancel: gone.
        colour_picker::store(&ctx, None);
        seen.push(row(false));
        assert_eq!(seen, [true, true, true, false]);
    }

    #[test]
    fn the_favourites_pass_shows_only_favourite_rows_and_sections_with_one() {
        let ctx = egui::Context::default();
        let mut options = DetailsViewOptions::default();
        options.favourites.insert(Favourite::new("Light", "Reach"));
        options.favourites.insert(Favourite::new(&class_group("Door"), "Hinge Offset"));
        let mut seen = Vec::new();
        frame_with(&ctx, &mut options, vec![], |ui| {
            assert!(has_favourites(ui.ctx()));
            favourites_pass(ui.ctx(), true);
            assert!(!shows_extras(ui), "no notes or presets among the favourites");
            assert_ne!(scoped(ui.ctx(), egui::Id::new("swatch")), egui::Id::new("swatch"));
            // Light has one, Rendering none.
            assert!(section_shows(ui, "Light", |ui| {
                shows_row(ui, "Brightness", true);
                shows_row(ui, "Reach", false);
            }));
            seen.push(shows_row(ui, "Brightness", true));
            seen.push(shows_row(ui, "Reach", false));
            assert!(!section_shows(ui, "Rendering", |ui| {
                shows_row(ui, "Hidden in game", true);
            }));
            assert!(!section_shows(ui, "Animation", |_| {}), "no rows: not among the favourites");
            // A class's fields by their class: the Door's, not the Lamp's.
            assert!(section_shows(ui, "Game Class", |ui| {
                shows_row(ui, "Class", true);
                set_group(ui.ctx(), &class_group("Door"));
                shows_row(ui, "Hinge Offset", false);
            }));
            seen.push(shows_row(ui, "Class", true));
            set_group(ui.ctx(), &class_group("Lamp"));
            seen.push(shows_row(ui, "Hinge Offset", false));
            set_group(ui.ctx(), &class_group("Door"));
            seen.push(shows_row(ui, "Hinge Offset", false));
            favourites_pass(ui.ctx(), false);
            // Every row again in its own section.
            assert!(shows_extras(ui) && scoped(ui.ctx(), egui::Id::new("swatch")) == egui::Id::new("swatch"));
            section_shows(ui, "Light", |_| {});
            seen.push(shows_row(ui, "Brightness", false));
        });
        assert_eq!(seen, [false, true, false, false, true, true]);

        // With Show Only Modified Properties too: only favourites that differ.
        options.only_modified = true;
        let mut seen = Vec::new();
        frame_with(&ctx, &mut options, vec![], |ui| {
            favourites_pass(ui.ctx(), true);
            assert!(!section_shows(ui, "Light", |ui| {
                shows_row(ui, "Reach", false);
            }), "Reach is at its default");
            set_group(ui.ctx(), &class_group("Door"));
            seen.push(shows_row(ui, "Hinge Offset", true));
            seen.push(shows_row(ui, "Hinge Offset", false));
            favourites_pass(ui.ctx(), false);
        });
        assert_eq!(seen, [true, false]);
    }

    #[test]
    fn favourites_are_added_and_removed_by_section_and_name() {
        let ctx = egui::Context::default();
        let mut options = DetailsViewOptions::default();
        let mut marks = Vec::new();
        frame_with(&ctx, &mut options, vec![], |ui| {
            section_shows(ui, "Light", |_| {});
            marks.push(favourite_of(ui.ctx(), "Reach"));
            toggle_favourite(ui.ctx(), "Reach");
            marks.push(favourite_of(ui.ctx(), "Reach"));
            section_shows(ui, "Physics", |_| {});
            marks.push(favourite_of(ui.ctx(), "Reach"));
        });
        assert_eq!(marks, [Some(false), Some(true), Some(false)]);
        assert_eq!(options.favourites.iter().collect::<Vec<_>>(), [&Favourite::new("Light", "Reach")]);
        // Outside Details (World Settings): no favourites.
        assert_eq!(favourite_of(&ctx, "Reach"), None);
        // Taken out again.
        frame_with(&ctx, &mut options, vec![], |ui| {
            section_shows(ui, "Light", |_| {});
            toggle_favourite(ui.ctx(), "Reach");
        });
        assert!(options.favourites.is_empty());
    }

    #[test]
    fn the_options_are_kept_as_ron() {
        let mut options = DetailsViewOptions { only_modified: true, ..default() };
        options.favourites.insert(Favourite::new(&class_group("Door"), "Hinge Offset"));
        let text = ron::ser::to_string_pretty(&options, default()).unwrap();
        assert_eq!(ron::from_str::<DetailsViewOptions>(&text).unwrap(), options);
        // A file from before favourites, or with nothing in it, still reads.
        assert_eq!(ron::from_str::<DetailsViewOptions>("(only_modified: true)").unwrap().only_modified, true);
        assert_eq!(ron::from_str::<DetailsViewOptions>("()").unwrap(), DetailsViewOptions::default());
    }

    #[test]
    fn rows_pinned_under_the_old_names_stay_pinned() {
        let old = r#"(only_modified: true, favourites: [
            (section: "Post Process", name: "Post Process Materials"),
            (section: "Post Process Volume Settings", name: "Infinite Extent (Unbound)"),
            (section: "Post Process Volume Settings", name: "Priority"),
            (section: "Brush Settings", name: "Size"),
            (section: "Actor class", name: "Class"),
            (section: "Actor class > Door", name: "Hinge Offset"),
            (section: "Light", name: "Reach"),
            (section: "Collision Volume", name: "Box Extent"),
            (section: "Collision Volume", name: "Collision Presets"),
            (section: "Collision Volume", name: "Triggered By"),
        ])"#;
        let options = DetailsViewOptions::from_ron(old).unwrap();
        assert!(options.only_modified);
        let pinned: Vec<_> = options.favourites.iter().map(|f| (f.section.as_str(), f.name.as_str())).collect();
        let mut expected = vec![
            ("Screen Effects", "Effects"),
            ("Effect Volume", "Everywhere"),
            ("Effect Volume", "Priority"),
            ("Box", "Size"),
            ("Game Class", "Class"),
            ("Game Class > Door", "Hinge Offset"),
            ("Light", "Reach"),
            ("Collision Volume", "Half Size"),
            ("Collision Volume", "Collision Filter"),
        ];
        expected.sort();
        assert_eq!(pinned, expected);
        assert!(DetailsViewOptions::from_ron("not ron").is_none());
    }
}
