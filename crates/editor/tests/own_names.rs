//! Rule 15: the editor shows its own panel, menu and feature names, never
//! Unreal's. Every text the editor's code writes (its string literals outside
//! the tests) is checked for Unreal's names from the rule's table and the
//! Unreal feature names it had before (Post Process Volume, Favorites...), and
//! for Unreal's own wording of menu lines and windows (Save Current Level,
//! Force Delete, Index [ 0 ]...). Every text counts, in any case, but the ones
//! used as ids (`egui::Id::new`, `.with`, `id_salt`) and a section's search
//! words. Comments may name Unreal (they say what a part is modelled on); a
//! line that has to read an old name (an older file's) is marked `// old name`.
//! The editor's command-line flags follow its names too (`--properties-menu`).

use std::path::Path;

/// Unreal's names and wording, and what ours are.
const UNREAL: [(&str, &str); 104] = [
    ("Outliner", "Scene"),
    ("Details", "Properties"),
    ("World Settings", "Level Settings"),
    ("Content Browser", "Assets"),
    ("Content Drawer", "Asset Tray"),
    ("Dock in Layout", "Dock as Tab"),
    ("Place Actors", "Create"),
    ("Quick Add", "Create"),
    ("Selection Mode", "Select"),
    ("Sequencer", "Timeline"),
    ("Output Log", "Console"),
    ("Message Log", "Messages"),
    ("Editor Preferences", "Preferences"),
    ("Viewport 1", "Viewport"),
    ("Default Editor Layout", "Default Layout"),
    ("Live Coding", "Hot Reload"),
    ("Post Process", "Screen Effects / Effect Volume"),
    ("Favorites", "Pinned"),
    ("Show Only Modified", "Only Changed Settings"),
    ("Eject", "Detach"),
    ("Selected Viewport", "In Viewport"),
    ("Copy Display Name", "Copy Name"),
    ("Infinite Extent", "Everywhere"),
    ("Level Editor", "Panels"),
    ("Actor", "Object (code keeps its Actor classes)"),
    ("Sound Class", "Sound Group"),
    ("Sound Mix", "Sound Volumes"),
    ("Data Asset", "Data File"),
    // Unreal's wording of menu lines, windows, tooltips and toasts (rule 15).
    ("Save Current Level", "Save Level"),
    ("Build Lighting", "Bake Lighting"),
    ("Lighting build", "Lighting baked"),
    ("Building lighting", "Baking lighting"),
    ("Unselect All", "Deselect All"),
    ("Snap to Floor", "Drop to Floor"),
    ("Load and Save", "Level"),
    ("Asset Actions", "Use"),
    ("Show in Explorer", "Show in Folder"),
    ("Copy File Path", "Copy Path"),
    ("Reference Viewer", "Where It's Used..."),
    ("Size Map", "Sizes..."),
    ("Delete Assets", "Delete from Assets"),
    ("Pending Deleted Assets", "To Delete"),
    ("Asset Referencers", "Used By"),
    ("Force Delete", "Delete Anyway"),
    ("Replace References", "Replace and Delete"),
    ("Array elements", "N items"),
    ("Index [", "[0]"),
    ("Adds Element", "Add an item at the end"),
    ("Removes All Elements", "Remove all items"),
    ("Hex Linear", "Linear Hex"),
    ("Hex sRGB", "Hex"),
    ("Current Asset", "Chosen"),
    ("Game View", "Hide Editor Shapes"),
    ("Screen Percentage", "Render Scale"),
    ("Custom Override", "Custom"),
    ("Current Mode", "Set by"),
    ("Use Defaults", "Back to Defaults"),
    ("Speed Scalar", "Multiplier"),
    ("Preserve Scale Ratio", "Keep Proportions"),
    ("Box Extent", "Half Size"),
    ("Collision Presets", "Collision Filter"),
    ("OverlapAll", "Overlap All"),
    ("OverlapOnlyPawn", "Overlap Characters"),
    ("Light Complexity", "Light Count"),
    // Project Settings' sections and rows (roadmap item 22).
    ("Maps & Modes", "Levels"),
    ("Game Default Map", "Start Level"),
    ("Editor Startup Map", "Editor Start Level"),
    ("Enhanced Input", "Input"),
    ("Mapping Context", "Context"),
    ("Action Mappings", "Actions"),
    ("Axis Mappings", "Actions"),
    ("Add Immediately", "On at Start"),
    ("Object Channel", "Object Kinds"),
    ("Trace Channel", "Ray Kinds"),
    ("Collision Profile", "Collision Filter"),
    ("OverlapAllDynamic", "Overlap All Movable"),
    ("PhysicsBody", "Physics Object"),
    ("WorldDynamic", "Movable"),
    ("Object Type", "Kind"),
    ("Collision Enabled", "Collision Filter (No Collision)"),
    ("Generate Overlap Events", "Overlap Events"),
    ("Simulation Generates Hit Events", "Hit Events"),
    ("BlockAll", "Solid"),
    ("BlockAllDynamic", "Solid Movable"),
    ("PhysicsActor", "Physics Object"),
    ("WorldStatic", "Static"),
    // Preferences' sections and rows (roadmap item 22).
    ("Application Scale", "Interface Size"),
    ("Display Units", "Show Units"),
    ("Load Level at Startup", "Startup Level"),
    ("Last Opened", "Last Level Opened"),
    ("Loading & Saving", "Autosave / Startup"),
    ("Frequency in Minutes", "Every"),
    ("Invert Mouse Look", "Invert Looking Up and Down"),
    ("Keyboard Shortcuts", "Shortcuts"),
    ("Translate Mode", "Move Tool"),
    ("Focus Viewport", "Focus Selected"),
    ("Show Mouse Cursor", "Free the Mouse"),
    // Export (roadmap item 48 part 2a).
    ("Platforms", "Export"),
    ("Package Project", "Export Game"),
    ("Packaging", "Export"),
    ("List of maps to include", "Levels to Export"),
    // Export's kinds (item 48 part 2b1).
    ("Binary Configuration", "Game Build"),
    ("Build Configuration", "Game Build"),
    ("Shipping", "Final"),
];

/// The string literals of `source` before its tests, each with the line it
/// starts on, leaving out comments, literals starting on a line marked
/// `// old name` and those used as ids or search words ([`is_id`]). Read as one
/// text, so a literal continued over lines (a `\` at a line's end) is one;
/// char literals (`'"'`) and raw strings are known.
fn texts(source: &str) -> Vec<(usize, String)> {
    let body = source.split("#[cfg(test)]\nmod tests").next().unwrap_or(source);
    let old_lines: Vec<bool> = body.lines().map(|l| l.trim_end().ends_with("// old name")).collect();
    let chars: Vec<char> = body.chars().collect();
    let mut found = Vec::new();
    let (mut i, mut line) = (0, 1);
    while i < chars.len() {
        match chars[i] {
            '\n' => line += 1,
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            // A char literal: '"', '\'', '\\' (a lifetime has no closing quote).
            '\'' if chars.get(i + 1) == Some(&'\\') => {
                i += 3;
                while i < chars.len() && chars[i] != '\'' {
                    i += 1;
                }
            }
            '\'' if chars.get(i + 2) == Some(&'\'') => i += 2,
            // A raw string: r"..." or r#"..."#.
            'r' if !chars.get(i.wrapping_sub(1)).is_some_and(|c| c.is_alphanumeric() || *c == '_')
                && matches!(chars.get(i + 1), Some('"' | '#')) =>
            {
                let hashes = chars[i + 1..].iter().take_while(|c| **c == '#').count();
                if chars.get(i + 1 + hashes) == Some(&'"') {
                    let (from, at) = (line, i + 2 + hashes);
                    let close: String = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
                    let rest: String = chars[at..].iter().collect();
                    let end = rest.find(&close).unwrap_or(rest.len());
                    let text = &rest[..end];
                    line += text.matches('\n').count();
                    if !old_lines[from - 1] && !is_id(&chars[..i]) {
                        found.push((from, text.to_owned()));
                    }
                    i = at + text.chars().count() + close.chars().count();
                    continue;
                }
            }
            '"' => {
                let (from, at) = (line, i);
                let mut text = String::new();
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    match chars[i] {
                        '\\' => {
                            i += 1;
                            match chars.get(i) {
                                // A line continued: the break and the next line's indent go.
                                Some('\n') => {
                                    line += 1;
                                    while chars.get(i + 1).is_some_and(|c| c.is_whitespace()) {
                                        i += 1;
                                        if chars[i] == '\n' {
                                            line += 1;
                                        }
                                    }
                                }
                                Some('n') => text.push('\n'),
                                Some(c) => text.push(*c),
                                None => {}
                            }
                        }
                        '\n' => {
                            line += 1;
                            text.push('\n');
                        }
                        c => text.push(c),
                    }
                    i += 1;
                }
                if !old_lines[from - 1] && !is_id(&chars[..at]) {
                    found.push((from, text));
                }
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// `word` in `text` as a word of its own, any case (so "DetailsView.ron",
/// `--details-menu` and `details_tab` aren't "Details", but "DETAILS" is).
fn has_word(text: &str, word: &str) -> bool {
    let (text, word) = (text.to_lowercase(), word.to_lowercase());
    let joined = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    text.match_indices(&word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(joined) && !after.is_some_and(joined)
    })
}

/// Whether a literal after `before` (the source up to its quote) is an id or
/// a section's search words, never shown: the first in `egui::Id::new(...)`,
/// `.with(...)` or `id_salt(...)` (a tuple's first too), `let words = ...`, or
/// a Properties section's second argument (the method `self.section("Model",
/// "mesh static ...")`; `theme::section(ui, "Title", ...)`'s title is shown).
fn is_id(before: &[char]) -> bool {
    let end: String = before.iter().rev().filter(|c| !c.is_whitespace()).take(80).collect::<Vec<_>>().into_iter().rev().collect();
    let call = ["Id::new(", ".with(", "id_salt("].iter().any(|f| end.ends_with(f) || end.ends_with(&format!("{f}(")));
    let words = end.ends_with("letwords=");
    let section = end.rfind(".section(").is_some_and(|at| {
        let args = &end[at + ".section(".len()..];
        args.ends_with(',') && args.matches(',').count() == 1 && !args.contains(['(', ')'])
    });
    call || words || section
}

#[test]
fn the_editor_shows_no_unreal_names() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut wrong = Vec::new();
    let mut files = 0;
    for entry in std::fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        files += 1;
        let source = std::fs::read_to_string(&path).unwrap();
        for (line, text) in texts(&source) {
            for (unreal, ours) in UNREAL {
                if has_word(&text, unreal) {
                    let file = path.file_name().unwrap().to_string_lossy();
                    wrong.push(format!("{file}:{line}: \"{text}\" says {unreal} (ours: {ours})"));
                }
            }
        }
    }
    assert!(files > 20, "the editor's sources in {}", src.display());
    assert!(wrong.is_empty(), "Unreal's names in the editor (rule 15):\n{}", wrong.join("\n"));
}

/// Words of Unreal's names that a flag can carry though the editor's text
/// doesn't: its Content Drawer, Favorites, array elements, toolbar and Show
/// Only Modified (the table's names are checked too, as flags write them).
const UNREAL_IN_FLAGS: [&str; 6] = ["drawer", "favourite", "favorite", "element", "toolbar", "only-modified"];

/// The Unreal names `flag` carries (`--details-menu`: Details), as words of a
/// flag: lowercase, joined by `-`.
fn unreal_in_flag(flag: &str) -> Vec<String> {
    let parts = format!("-{}-", flag.trim_start_matches('-').to_lowercase());
    let table = UNREAL.iter().map(|(unreal, _)| unreal.to_lowercase().replace(' ', "-"));
    table
        .chain(UNREAL_IN_FLAGS.iter().map(|w| (*w).to_owned()))
        .filter(|word| parts.contains(&format!("-{word}-")))
        .collect()
}

#[test]
fn the_editor_flags_carry_no_unreal_names() {
    // Every command-line flag the editor reads (a text starting with `--`)
    // follows its own names: `--properties-menu`, not `--details-menu`. The old
    // names still read are marked `// old name` (`screenshot::OLD_FLAGS`).
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut flags, mut wrong) = (0, Vec::new());
    for entry in std::fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for (line, text) in texts(&source) {
            let Some(flag) = text.strip_prefix("--").and_then(|t| t.split_whitespace().next()) else { continue };
            flags += 1;
            for unreal in unreal_in_flag(flag) {
                let file = path.file_name().unwrap().to_string_lossy();
                wrong.push(format!("{file}:{line}: --{flag} says {unreal}"));
            }
        }
    }
    assert!(flags > 30, "the editor's flags in {}: {flags}", src.display());
    assert!(wrong.is_empty(), "Unreal's names in the editor's flags (rule 15):\n{}", wrong.join("\n"));
}

#[test]
fn the_flag_check_finds_unreal_words() {
    assert_eq!(unreal_in_flag("--details-menu"), ["details"]);
    assert_eq!(unreal_in_flag("--content-drawer"), ["content-drawer", "drawer"]);
    assert_eq!(unreal_in_flag("--world-settings"), ["world-settings"]);
    assert_eq!(unreal_in_flag("--screen-percentage"), ["screen-percentage"]);
    assert_eq!(unreal_in_flag("--details-element-menu"), ["details", "element"]);
    assert_eq!(unreal_in_flag("--toolbar-menu"), ["toolbar"]);
    for ours in ["--properties-menu", "--asset-tray", "--render-scale", "--top-bar-menu", "--bake-lighting", "--select", "--properties-pin"] {
        assert!(unreal_in_flag(ours).is_empty(), "{ours}: {:?}", unreal_in_flag(ours));
    }
}

#[test]
fn the_check_finds_a_name_and_skips_comments_and_old_names() {
    let source = "let a = \"Open the Outliner\";\n// \"Details\" in a comment\nconst OLD: &str = \"Details\"; // old name\nlet b = \"DetailsView.ron\";\n#[cfg(test)]\nmod tests {\n    \"Sequencer\"\n}";
    let found = texts(source);
    assert_eq!(found, [(1, "Open the Outliner".to_owned()), (4, "DetailsView.ron".to_owned())]);
    assert!(has_word(&found[0].1, "Outliner"));
    assert!(!has_word(&found[1].1, "Details"));
    assert_eq!(texts("let c = \"say \\\"Quick Add\\\" here\";")[0].1, "say \"Quick Add\" here");
}

#[test]
fn the_check_reads_continued_raw_and_char_literals() {
    // A literal over two lines (a `\` at the end of the first): one text,
    // from the line it starts on; the line after it counted right.
    let source = "let q = '\"';\nlet a = \"No tracks. \\\n     Bake one in the Details panel.\";\nlet b = \"Sequencer\";\nlet r = r#\"a \"Quick Add\" b\"#;";
    let found = texts(source);
    assert_eq!(
        found,
        [
            (2, "No tracks. Bake one in the Details panel.".to_owned()),
            (4, "Sequencer".to_owned()),
            (5, "a \"Quick Add\" b".to_owned()),
        ]
    );
    // Any case, as a word; ids and flags aren't words of the UI.
    assert!(has_word("LEVEL EDITOR", "Level Editor") && has_word("CURRENT ACTOR", "Actor"));
    assert!(!has_word("--details-menu", "Details") && !has_word("details_tab", "Details") && !has_word("Actors2", "Actor"));
}

#[test]
fn the_check_reads_lowercase_texts_but_not_ids_or_search_words() {
    // Lowercase words glued into a sentence are read too.
    let source = "let a = format!(\"{} actor selected\", n);\n\
        let id = egui::Id::new(\"details array\");\n\
        let b = id.with((\"details row\", 1));\n\
        ui.push_id(1, |ui| egui::ComboBox::from_id_salt(\"details preset\"));\n\
        let words = \"post process materials\";\n\
        self.section(\"Model\", \"mesh actor\", |ui, _| {});\n\
        self.section(title, \"actor words\", |ui, _| {});\n\
        theme::section(ui, \"Actor\", |ui| {});\n\
        field(ui, \"Name\", \"the actor's name\", &mut v);";
    let found: Vec<String> = texts(source).into_iter().map(|(_, t)| t).collect();
    assert_eq!(found, ["{} actor selected", "Model", "Actor", "Name", "the actor's name"]);
    assert!(has_word(&found[0], "Actor") && has_word("Index [ 0 ]", "Index ["));
}
