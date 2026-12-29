#pragma once
#include <functional>
#include <nos/actor.hpp>

/// The Apartment's screen options: a menu over the view, opened with the action
/// "OpenMenu" (Tab), and keys. Each change is applied and saved for the player (engine:
/// `settings`).
///
/// The menu (made from code, over the player's view): FULL SCREEN and VSYNC
/// check boxes, a RENDER SCALE slider, an FPS LIMIT text box (Enter or clicking
/// elsewhere uses what's typed; empty for no limit), the WINDOW SIZE list of the
/// monitor's sizes, MATERIALS (how finely materials are drawn: Low, Medium,
/// High; a click goes on to the next, `settings.set_material_quality`), and
/// BACK; with `per_pixel_options` also TONE MAPPING,
/// BLOOM, AMBIENT OCCLUSION and VOLUMETRIC FOG (a click goes on to the next
/// quality). While it's open the game is paused (`world.set_paused`), the mouse
/// works the menu and the game reads no keys (input mode Widgets); BACK gives
/// them back and the game goes on.
///
/// Beside it, CONTROLS: the actions in `controls` with the keys played for them
/// now (`input.keys_for_action`, `input.binding_value`). Click one and press a
/// key: it's the player's key for the line instead (`input.bind_player_key`,
/// in place of the game's keys that give the line's value; saved at once),
/// read with `input.keys_just_pressed`, which a menu
/// gets in the Widgets mode while the game reads no keys; so the key pressed
/// doesn't also do its action. Escape cancels, and so does a click on the menu
/// (`widgets.is_hovered`), which then does what it does (BACK, another line, or
/// the waiting line again); a mouse button is chosen by clicking outside the
/// menu. (In the editor's Play, Esc stops Play, as in Unreal: click to cancel.)
/// DEFAULT KEYS puts the game's own keys back (`input.reset_player_keys`): those
/// of Project Settings > Input and of the classes that bind their own.
///
/// In its place, through the tabs at its top, SOUND: a slider for each line of
/// `volumes`, the volume of every sound or of one sound group
/// (`settings.set_master_volume`, `set_sound_group_volume`), heard and saved at
/// once. In the options, MOUSE SPEED (a slider) and INVERT MOUSE (a check box)
/// keep the player's settings `mouse_speed_setting` and `invert_mouse_setting`
/// (`settings.set_number`, `set_flag`, saved at once), which the PlayerCharacter
/// reads.
///
/// What the player sets here is kept between runs, in their own folder for the
/// game (the engine's `settings`).
///
/// A menu opens it with the event "open" (the main menu's and the pause menu's
/// OPTIONS): then BACK tells that menu "options_closed" and leaves the game paused and
/// the mouse with the menus.
///
/// Its keys are input actions in the project's mapping context "ScreenOptions"
/// ("OpenMenu", "NextRenderScale", "NextWindowSize"), except Alt+Enter.
/// The keys, while the menu is closed:
/// - Alt+Enter: a window or borderless full screen.
/// - F10: the next render scale in `scales` (1 is sharp, 0.4 the PS2's big pixels).
/// - F11: the next window size the monitor has, smaller than the monitor.
class ScreenOptions : public nos::Actor {
public:
    /// The menu works while it has the game paused.
    static constexpr bool ticks_when_paused = true;

    /// Render scales F10 goes through, in order.
    std::string scales = "1 0.5 0.4 0.25";
    /// The menu is open as play starts.
    bool start_open = false;
    /// TONE MAPPING, BLOOM, AMBIENT OCCLUSION and VOLUMETRIC FOG are listed: for
    /// a game lit per pixel. Lit per vertex they change nothing, so they're left out.
    bool per_pixel_options = false;
    /// What CONTROLS lists, separated by commas: the name shown, the mapping
    /// context and the action, and, for one key of an action whose keys give
    /// different values ("Move"), the value it gives ("0 1 0"; else 1 0 0).
    std::string controls =
        "FORWARD:Player:Move:0 1 0, BACK:Player:Move:0 -1 0, LEFT:Player:Move:-1 0 0, "
        "RIGHT:Player:Move:1 0 0, RUN:Player:Run, JUMP:Player:Jump, VIEW:Player:SwitchView, "
        "USE:Hands:Use, INVENTORY:Inventory:OpenInventory, LOOK AT:Inventory:LookAt, PUT DOWN:Inventory:PutDown, "
        "FLASHLIGHT:Flashlight:Flashlight, OPTIONS:ScreenOptions:OpenMenu";
    /// The CONTROLS line (its name shown, "JUMP") waiting for a key as play
    /// starts; empty for none. Only with start open.
    std::string start_rebinding;
    /// SOUND shown instead of CONTROLS as play starts. Only with start open.
    bool start_on_sound = false;
    /// What SOUND lists, separated by commas: the name shown and the sound group
    /// (Project Settings > Sound) its slider sets for the player; a name alone
    /// sets the volume of every sound. Empty: no SOUND (nor tabs).
    std::string volumes = "VOLUME, MUSIC:Music, EFFECTS:Effects, AMBIENCE:Ambience, VOICES:Voice";
    /// The player's setting MOUSE SPEED keeps (a number, 0.25 to 3, 1 while
    /// unset), as the PlayerCharacter's field of that name reads it; empty: no
    /// MOUSE SPEED.
    std::string mouse_speed_setting = "mouse_speed";
    /// The player's setting INVERT MOUSE keeps (a flag); empty: no INVERT MOUSE.
    std::string invert_mouse_setting = "invert_mouse";

    static void fields(nos::Fields<ScreenOptions>& f) {
        f.add("scales", &ScreenOptions::scales);
        f.add("start_open", &ScreenOptions::start_open);
        f.add("per_pixel_options", &ScreenOptions::per_pixel_options);
        f.add("controls", &ScreenOptions::controls);
        f.add("start_rebinding", &ScreenOptions::start_rebinding).edit_condition("start_open").edit_condition_hides();
        f.add("start_on_sound", &ScreenOptions::start_on_sound).edit_condition("start_open").edit_condition_hides();
        f.add("volumes", &ScreenOptions::volumes);
        f.add("mouse_speed_setting", &ScreenOptions::mouse_speed_setting);
        f.add("invert_mouse_setting", &ScreenOptions::invert_mouse_setting);
    }

    static void answers(nos::EventList& e) {
        e.add("open", "Opens the menu for another menu, which BACK tells \"options_closed\"");
    }

    void on_begin() override;
    void on_tick(float dt) override;
    void on_event(const std::string& name, nos::Entity from) override;

private:
    /// The menu that opened it (event "open"); none when opened by its key.
    nos::Entity opener;
    /// The menu's panel, and its controls.
    nos::Entity menu;
    nos::Entity full_screen;
    nos::Entity vsync;
    nos::Entity render_scale;
    nos::Entity fps_limit;
    nos::Entity materials_text;
    /// Only with `per_pixel_options`.
    nos::Entity tone_mapping;
    nos::Entity bloom_text;
    nos::Entity occlusion_text;
    nos::Entity fog_text;
    bool open = false;

    /// A line of CONTROLS: an action's key (or the one of its keys that gives
    /// `value`), and the text on its button.
    struct Control {
        std::string name;
        std::string context;
        std::string action;
        nos::Vec3 value;
        nos::Entity button;
        nos::Entity key_text;
        /// What its text says now.
        std::string shown;
    };
    nos::Entity controls_panel;
    std::vector<Control> control_list;
    /// MOUSE SPEED and INVERT MOUSE, if there are.
    nos::Entity mouse_speed;
    nos::Entity invert_mouse;
    /// A line of SOUND: its name shown, the group it sets (none: every sound),
    /// and its slider while SOUND is shown.
    struct Volume {
        std::string name;
        std::string group;
        bool every_sound;
        nos::Entity slider;
    };
    /// The row of panels; SOUND, while it's shown instead of CONTROLS.
    nos::Entity panels_row;
    nos::Entity sound_panel;
    bool sound_shown = false;
    std::vector<Volume> volume_list;
    /// The line waiting for a key, or -1.
    int listening = -1;
    /// The line whose wait a click on the menu ended, until its button's click
    /// comes (so clicking the waiting line again cancels), or -1.
    int cancelled_by_click = -1;

    void make_menu();
    /// A row of the menu: its name, then what's added to it.
    nos::Entity add_row(nos::Entity column, const std::string& label, float label_width = 124.0f);
    nos::Entity add_text(nos::Entity parent, const std::string& text, float size = 16.0f);
    /// A row whose button shows an effect's quality, `clicked` when pressed;
    /// gives the button's text, named `name` + "Quality".
    nos::Entity add_quality(nos::Entity column, const std::string& label, const std::string& name, std::function<void()> clicked);
    void open_menu();
    void close_menu();
    /// The controls show what's chosen now.
    void show_settings();
    void use_fps_limit(const std::string& typed);
    void next_bloom_quality();
    void next_occlusion_quality();
    void next_fog_quality();
    void next_material_quality();
    /// The window sizes the monitor has, smaller than it.
    std::vector<nos::UVec2> window_sizes();
    void use_window_size(nos::UVec2 size);
    void next_render_scale();
    void next_window_size();
    /// CONTROLS, from `controls`, beside the options.
    void make_controls();
    /// SOUND, from `volumes`, in CONTROLS' place.
    void make_sound();
    /// The title of CONTROLS or SOUND: with SOUND's lines, the tabs that show either.
    void add_tabs(nos::Entity column, const std::string& title);
    /// SOUND, or CONTROLS, beside the options.
    void show_page(bool to_sound);
    /// A row with a slider called `name`, from `low` to `high` by `step`.
    nos::Entity add_slider(nos::Entity column, const std::string& label, const std::string& name, float low, float high,
                           float step, float label_width);
    /// The panels' parts the mouse can be over.
    bool menu_hovered();
    /// The keys of a line, bound now.
    std::vector<std::string> keys_of(const Control& control);
    /// Each line shows its keys, or that it waits for one (its text set only
    /// when that changes).
    void show_keys();
    /// Waits for a key for line `index`.
    void listen(int index);
    /// The key pressed while waiting: the player's for the line, or Escape cancels.
    void use_pressed_key();
    /// DEFAULT KEYS: the game's own keys again, for this run and later ones.
    void use_default_keys();
};
