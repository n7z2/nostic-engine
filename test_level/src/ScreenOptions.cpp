#include "ScreenOptions.h"

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdlib>
#include <optional>
#include <sstream>
#include <string>
#include <vector>

namespace {
const nos::Colour bone{0.95f, 0.95f, 0.9f};

/// Without the spaces around it.
std::string trimmed(const std::string& part) {
    size_t first = part.find_first_not_of(' ');
    size_t last = part.find_last_not_of(' ');
    return first == std::string::npos ? std::string() : part.substr(first, last - first + 1);
}
}  // namespace

void ScreenOptions::on_begin() {
    // Its keys are actions in the project's mapping context "ScreenOptions".
    // Alt+Enter stays two keys read as they are (a chord, which actions don't
    // have yet).
    open = false;
    opener = nos::Entity();
    make_menu();
    if (start_open) {
        open_menu();
        // A CONTROLS line waiting for its key as play starts.
        for (size_t i = 0; i < control_list.size(); i++) {
            if (control_list[i].name == start_rebinding) listen(static_cast<int>(i));
        }
        if (start_on_sound) show_page(true);
    }
}

void ScreenOptions::on_tick(float) {
    // While the menu is open the game reads no keys: BACK closes it. Waiting
    // for a key to rebind with, the menu reads it. The keys shown follow what's
    // bound (a class binding its own after the menu opened).
    if (open) {
        if (listening >= 0) {
            use_pressed_key();
        } else if (!input.keys_just_pressed().empty()) {
            // A new press: the click that cancelled has had its say.
            cancelled_by_click = -1;
        }
        show_keys();
        return;
    }
    // Not over another screen that has the game paused (the Inventory's).
    if (world.is_paused()) return;
    if (input.action_started("OpenMenu")) {
        open_menu();
        return;
    }
    if (input.is_down("Alt") && input.just_pressed("Enter")) {
        bool windowed = settings.window_mode() == nos::WindowMode::Windowed;
        settings.set_window_mode(windowed ? nos::WindowMode::Borderless : nos::WindowMode::Windowed);
        settings.apply();
        log.info(windowed ? "Borderless full screen" : "In a window");
    }
    if (input.action_started("NextRenderScale")) next_render_scale();
    if (input.action_started("NextWindowSize")) next_window_size();
}

nos::Entity ScreenOptions::add_text(nos::Entity parent, const std::string& text, float size) {
    nos::Entity words = widgets.add(parent, nos::WidgetType::Text, text);
    widgets.set_text(words, text);
    widgets.set_font(words, "", size);
    widgets.set_colour(words, bone);
    return words;
}

nos::Entity ScreenOptions::add_row(nos::Entity column, const std::string& label, float label_width) {
    nos::Entity row = widgets.add(column, nos::WidgetType::Row, label + " Row");
    widgets.set_gap(row, 8.0f, 0.0f);
    widgets.set_alignment(row, nos::Align::Fill, nos::Align::Start);
    nos::Entity name = add_text(row, label);
    widgets.set_size(name, label_width, 0.0f);
    widgets.set_alignment(name, nos::Align::Start, nos::Align::Centre);
    return row;
}

void ScreenOptions::make_menu() {
    // Dark panels at the left, over everything else on the screen: the
    // options, and CONTROLS (or SOUND, its tab) beside them, their tops in line.
    // Together no wider than a picture that's a little narrower than 4:3.
    nos::Entity root = widgets.create_on_screen(10);
    nos::Entity panels = widgets.add(root, nos::WidgetType::Row, "Panels");
    panels_row = panels;
    widgets.set_anchor(panels, nos::Anchor::Left);
    widgets.set_position(panels, 12.0f, 0.0f);
    widgets.set_gap(panels, 8.0f, 0.0f);
    menu = widgets.add(panels, nos::WidgetType::Box, "Options");
    widgets.set_alignment(menu, nos::Align::Start, nos::Align::Start);
    widgets.set_size(menu, 292.0f, 0.0f);
    widgets.set_padding(menu, 12.0f, 12.0f, 12.0f, 12.0f);
    widgets.set_colour(menu, {0.05f, 0.05f, 0.07f, 0.9f});
    widgets.set_edge(menu, 1.0f, bone);
    widgets.set_visible(menu, false);
    nos::Entity column = widgets.add(menu, nos::WidgetType::Column, "Lines");
    widgets.set_gap(column, 0.0f, 10.0f);
    widgets.set_alignment(column, nos::Align::Fill, nos::Align::Start);
    add_text(column, "OPTIONS", 20.0f);

    full_screen = widgets.add(add_row(column, "FULL SCREEN"), nos::WidgetType::CheckBox, "FullScreen");
    widgets.set_alignment(full_screen, nos::Align::Start, nos::Align::Centre);
    widgets.on_check_changed(full_screen, [this](bool on) {
        settings.set_window_mode(on ? nos::WindowMode::Borderless : nos::WindowMode::Windowed);
        settings.apply();
    });

    vsync = widgets.add(add_row(column, "VSYNC"), nos::WidgetType::CheckBox, "Vsync");
    widgets.set_alignment(vsync, nos::Align::Start, nos::Align::Centre);
    widgets.on_check_changed(vsync, [this](bool on) {
        settings.set_vsync_enabled(on);
        settings.apply();
    });

    render_scale = widgets.add(add_row(column, "RENDER SCALE"), nos::WidgetType::Slider, "RenderScale");
    widgets.set_alignment(render_scale, nos::Align::Start, nos::Align::Centre);
    widgets.set_range(render_scale, 0.25f, 1.0f, 0.05f);
    widgets.set_colour(render_scale, {0.8f, 0.2f, 0.15f});
    widgets.on_value_changed(render_scale, [this](float scale) {
        settings.set_render_scale(scale);
        settings.apply();
    });

    fps_limit = widgets.add(add_row(column, "FPS LIMIT"), nos::WidgetType::TextBox, "FpsLimit");
    widgets.set_alignment(fps_limit, nos::Align::Start, nos::Align::Centre);
    widgets.set_padding(fps_limit, 4.0f, 2.0f, 4.0f, 2.0f);
    widgets.set_hint(fps_limit, "NO LIMIT");
    widgets.set_max_length(fps_limit, 3);
    widgets.on_text_committed(fps_limit, [this](const std::string& typed, nos::TextCommit how) {
        // Escape leaves the limit as it was.
        if (how == nos::TextCommit::Escape) show_settings();
        else use_fps_limit(typed);
    });

    materials_text = add_quality(column, "MATERIALS", "Materials", [this] { next_material_quality(); });

    if (per_pixel_options) {
        tone_mapping = widgets.add(add_row(column, "TONE MAPPING"), nos::WidgetType::CheckBox, "ToneMapping");
        widgets.set_alignment(tone_mapping, nos::Align::Start, nos::Align::Centre);
        widgets.on_check_changed(tone_mapping, [this](bool on) {
            settings.set_tone_mapping_enabled(on);
            settings.apply();
        });
        bloom_text = add_quality(column, "BLOOM", "Bloom", [this] { next_bloom_quality(); });
        occlusion_text = add_quality(column, "AMBIENT OCCLUSION", "Occlusion", [this] { next_occlusion_quality(); });
        fog_text = add_quality(column, "VOLUMETRIC FOG", "Fog", [this] { next_fog_quality(); });
    }

    // The mouse, kept for the player at once (the PlayerCharacter reads it).
    mouse_speed = nos::Entity();
    invert_mouse = nos::Entity();
    if (!mouse_speed_setting.empty()) {
        mouse_speed = add_slider(column, "MOUSE SPEED", "MouseSpeed", 0.25f, 3.0f, 0.05f, 124.0f);
        widgets.on_value_changed(mouse_speed, [this](float speed) {
            settings.set_number(mouse_speed_setting, speed);
            settings.save();
        });
    }
    if (!invert_mouse_setting.empty()) {
        invert_mouse = widgets.add(add_row(column, "INVERT MOUSE"), nos::WidgetType::CheckBox, "InvertMouse");
        widgets.set_alignment(invert_mouse, nos::Align::Start, nos::Align::Centre);
        widgets.on_check_changed(invert_mouse, [this](bool on) {
            settings.set_flag(invert_mouse_setting, on);
            settings.save();
        });
    }

    // The monitor's window sizes, in a list that scrolls.
    add_text(column, "WINDOW SIZE");
    nos::Entity sizes = widgets.add(column, nos::WidgetType::ScrollBox, "WindowSizes");
    widgets.set_gap(sizes, 0.0f, 4.0f);
    widgets.set_alignment(sizes, nos::Align::Fill, nos::Align::Start);
    widgets.set_size(sizes, 0.0f, 64.0f);
    for (nos::UVec2 size : window_sizes()) {
        std::string name = std::to_string(size.x) + " X " + std::to_string(size.y);
        nos::Entity button = widgets.add(sizes, nos::WidgetType::Button, "Size " + name);
        // A line of the list, lit under the mouse.
        widgets.set_alignment(button, nos::Align::Fill, nos::Align::Start);
        widgets.set_padding(button, 4.0f, 0.0f, 4.0f, 0.0f);
        widgets.set_button_colours(button, {0.0f, 0.0f, 0.0f, 0.0f}, {0.3f, 0.3f, 0.32f}, {0.15f, 0.15f, 0.17f});
        widgets.set_edge(button, 0.0f, bone);
        add_text(button, name);
        widgets.on_clicked(button, [this, size] { use_window_size(size); });
    }

    nos::Entity back = widgets.add(column, nos::WidgetType::Button, "Back");
    widgets.set_alignment(back, nos::Align::End, nos::Align::Start);
    widgets.set_padding(back, 10.0f, 3.0f, 10.0f, 3.0f);
    add_text(back, "BACK");
    widgets.on_clicked(back, [this] { close_menu(); });

    // SOUND's lines: "NAME[:Group]", separated by commas; a name alone is every sound.
    volume_list.clear();
    std::istringstream list(volumes);
    for (std::string line; std::getline(list, line, ',');) {
        size_t colon = line.find(':');
        std::string name = trimmed(line.substr(0, colon));
        if (name.empty()) continue;
        std::string group = colon == std::string::npos ? "" : trimmed(line.substr(colon + 1));
        volume_list.push_back(Volume{name, group, colon == std::string::npos, nos::Entity()});
    }
    sound_shown = false;
    sound_panel = nos::Entity();
    make_controls();
}

nos::Entity ScreenOptions::add_slider(nos::Entity column, const std::string& label, const std::string& name, float low,
                                      float high, float step, float label_width) {
    nos::Entity slider = widgets.add(add_row(column, label, label_width), nos::WidgetType::Slider, name);
    widgets.set_alignment(slider, nos::Align::Start, nos::Align::Centre);
    widgets.set_range(slider, low, high, step);
    widgets.set_colour(slider, {0.8f, 0.2f, 0.15f});
    return slider;
}

void ScreenOptions::add_tabs(nos::Entity column, const std::string& title) {
    if (volume_list.empty()) {
        add_text(column, title, 20.0f);
        return;
    }
    // CONTROLS and SOUND share the place beside the options: the one shown lit.
    nos::Entity tabs = widgets.add(column, nos::WidgetType::Row, "Tabs");
    widgets.set_gap(tabs, 16.0f, 0.0f);
    for (bool to_sound : {false, true}) {
        std::string name = to_sound ? "SOUND" : "CONTROLS";
        nos::Entity tab = widgets.add(tabs, nos::WidgetType::Button, "Tab " + name);
        widgets.set_button_colours(tab, {0.0f, 0.0f, 0.0f, 0.0f}, {0.3f, 0.3f, 0.32f}, {0.15f, 0.15f, 0.17f});
        widgets.set_edge(tab, 0.0f, bone);
        nos::Entity text = add_text(tab, name, 20.0f);
        if (to_sound != sound_shown) widgets.set_colour(text, {0.45f, 0.45f, 0.45f});
        widgets.on_clicked(tab, [this, to_sound] { show_page(to_sound); });
    }
}

void ScreenOptions::show_page(bool to_sound) {
    if (to_sound == sound_shown || volume_list.empty()) return;
    // The other page in its place; a key waited for is forgotten.
    listening = -1;
    cancelled_by_click = -1;
    if (sound_shown) {
        widgets.remove(sound_panel);
        sound_panel = nos::Entity();
        for (Volume& volume : volume_list) volume.slider = nos::Entity();
    } else {
        widgets.remove(controls_panel);
        controls_panel = nos::Entity();
        control_list.clear();
    }
    sound_shown = to_sound;
    if (to_sound) make_sound();
    else make_controls();
    nos::Entity shown = to_sound ? sound_panel : controls_panel;
    widgets.set_visible(shown, open);
    show_settings();
    show_keys();
}

void ScreenOptions::make_sound() {
    // A panel like CONTROLS, in its place.
    sound_panel = widgets.add(panels_row, nos::WidgetType::Box, "Sound");
    widgets.set_alignment(sound_panel, nos::Align::Start, nos::Align::Start);
    widgets.set_size(sound_panel, 270.0f, 0.0f);
    widgets.set_padding(sound_panel, 12.0f, 8.0f, 12.0f, 12.0f);
    widgets.set_colour(sound_panel, {0.05f, 0.05f, 0.07f, 0.9f});
    widgets.set_edge(sound_panel, 1.0f, bone);
    widgets.set_visible(sound_panel, false);
    nos::Entity column = widgets.add(sound_panel, nos::WidgetType::Column, "Sound Lines");
    widgets.set_gap(column, 0.0f, 10.0f);
    widgets.set_alignment(column, nos::Align::Fill, nos::Align::Start);
    add_tabs(column, "SOUND");
    for (Volume& volume : volume_list) {
        volume.slider = add_slider(column, volume.name, "Volume " + volume.name, 0.0f, 1.0f, 0.05f, 104.0f);
        Volume line = volume;
        // Heard at once, and kept for the player.
        widgets.on_value_changed(volume.slider, [this, line](float value) {
            if (line.every_sound) settings.set_master_volume(value);
            else settings.set_sound_group_volume(line.group, value);
            settings.apply();
        });
    }
}

bool ScreenOptions::menu_hovered() {
    nos::Entity beside = sound_shown ? sound_panel : controls_panel;
    return widgets.is_hovered(menu) || widgets.is_hovered(beside);
}

void ScreenOptions::make_controls() {
    // A panel like the menu's, just right of it.
    controls_panel = widgets.add(panels_row, nos::WidgetType::Box, "Controls");
    widgets.set_alignment(controls_panel, nos::Align::Start, nos::Align::Start);
    widgets.set_size(controls_panel, 270.0f, 0.0f);
    widgets.set_padding(controls_panel, 12.0f, 8.0f, 12.0f, 8.0f);
    widgets.set_colour(controls_panel, {0.05f, 0.05f, 0.07f, 0.9f});
    widgets.set_edge(controls_panel, 1.0f, bone);
    widgets.set_visible(controls_panel, false);
    nos::Entity column = widgets.add(controls_panel, nos::WidgetType::Column, "Control Lines");
    // Lines 1 px apart: with DEFAULT KEYS the panel stays inside a 720-high screen.
    widgets.set_gap(column, 0.0f, 1.0f);
    widgets.set_alignment(column, nos::Align::Fill, nos::Align::Start);
    add_tabs(column, "CONTROLS");

    // "NAME:Context:Action[:x y z]", separated by commas.
    control_list.clear();
    std::istringstream list(controls);
    for (std::string line; std::getline(list, line, ',');) {
        std::vector<std::string> parts;
        std::istringstream fields(line);
        for (std::string part; std::getline(fields, part, ':');) {
            size_t first = part.find_first_not_of(' ');
            size_t last = part.find_last_not_of(' ');
            parts.push_back(first == std::string::npos ? "" : part.substr(first, last - first + 1));
        }
        if (parts.size() < 3 || parts[0].empty()) continue;
        Control control{parts[0], parts[1], parts[2], nos::Vec3(1.0f, 0.0f, 0.0f), nos::Entity(), nos::Entity(), ""};
        if (parts.size() > 3) {
            std::istringstream value(parts[3]);
            value >> control.value.x >> control.value.y >> control.value.z;
        }
        control_list.push_back(control);
    }
    for (size_t i = 0; i < control_list.size(); i++) {
        Control& control = control_list[i];
        nos::Entity row = add_row(column, control.name, 104.0f);
        nos::Entity button = widgets.add(row, nos::WidgetType::Button, "Rebind " + control.name);
        widgets.set_size(button, 132.0f, 0.0f);
        widgets.set_padding(button, 6.0f, 1.0f, 6.0f, 1.0f);
        widgets.set_alignment(button, nos::Align::Start, nos::Align::Centre);
        control.key_text = widgets.add(button, nos::WidgetType::Text, "Key " + control.name);
        widgets.set_font(control.key_text, "", 16.0f);
        widgets.set_colour(control.key_text, bone);
        int index = static_cast<int>(i);
        control.button = button;
        widgets.on_clicked(button, [this, index] { listen(index); });
    }
    for (const char* line : {"CLICK ONE, THEN PRESS A KEY.", "MOUSE: CLICK OUTSIDE THE MENU.", "ESC OR A CLICK ON IT CANCELS."}) {
        nos::Entity hint = add_text(column, line, 12.0f);
        widgets.set_colour(hint, {0.6f, 0.6f, 0.6f});
        // One line high: measured as wrapped word by word, the hints made the
        // panel far taller than what's in it.
        widgets.set_size(hint, 0.0f, 15.0f);
    }
    nos::Entity defaults = widgets.add(column, nos::WidgetType::Button, "Default Keys");
    widgets.set_alignment(defaults, nos::Align::End, nos::Align::Start);
    widgets.set_padding(defaults, 8.0f, 1.0f, 8.0f, 1.0f);
    add_text(defaults, "DEFAULT KEYS", 12.0f);
    widgets.on_clicked(defaults, [this] { use_default_keys(); });
}

std::vector<std::string> ScreenOptions::keys_of(const Control& control) {
    std::vector<std::string> keys;
    for (const std::string& key : input.keys_for_action(control.action)) {
        std::optional<nos::Vec3> value = input.binding_value(control.context, control.action, key);
        if (value && (*value - control.value).length() < 0.001f) keys.push_back(key);
    }
    return keys;
}

void ScreenOptions::show_keys() {
    for (size_t i = 0; i < control_list.size(); i++) {
        Control& control = control_list[i];
        std::string shown;
        if (static_cast<int>(i) == listening) {
            shown = "PRESS A KEY";
        } else {
            for (const std::string& key : keys_of(control)) {
                if (!shown.empty()) shown += " / ";
                for (char c : key) shown += static_cast<char>(std::toupper(static_cast<unsigned char>(c)));
            }
            if (shown.empty()) shown = "-";
        }
        if (shown != control.shown) {
            widgets.set_text(control.key_text, shown);
            control.shown = shown;
        }
    }
}

void ScreenOptions::listen(int index) {
    // The line whose wait the press of this click ended: clicking it again
    // cancels rather than waiting once more.
    bool again = index == cancelled_by_click;
    cancelled_by_click = -1;
    listening = again ? -1 : index;
    show_keys();
}

void ScreenOptions::use_pressed_key() {
    std::vector<std::string> pressed = input.keys_just_pressed();
    if (pressed.empty()) return;
    int index = listening;
    const Control& control = control_list[index];
    listening = -1;
    bool escape = std::find(pressed.begin(), pressed.end(), "Escape") != pressed.end();
    // A click on the menu itself (BACK, another line, this one again) isn't the
    // key: it cancels and goes on to what it's on. A mouse button is chosen by
    // clicking outside the menu (Unreal's key selector: a click elsewhere takes
    // its focus, so it stops waiting).
    bool on_menu = pressed.front() == "MouseLeft" && menu_hovered();
    if (on_menu) cancelled_by_click = index;
    if (!escape && !on_menu) {
        // The player's key for the line, played in place of the game's keys that
        // give its value, and kept for them in later runs. The key pressed does
        // nothing now: the game reads no keys while the menu is open, and the
        // keys held as it closes count once pressed again.
        const std::string& key = pressed.front();
        if (input.bind_player_key(control.context, control.action, key, control.value)) {
            settings.save();
            log.info(control.name + " is " + key);
        }
    }
}

void ScreenOptions::use_default_keys() {
    // The player's keys forgotten: the game's own again, in later runs too.
    input.reset_player_keys();
    settings.save();
    listening = -1;
    show_keys();
}

nos::Entity ScreenOptions::add_quality(nos::Entity column, const std::string& label, const std::string& name,
                                       std::function<void()> clicked) {
    nos::Entity button = widgets.add(add_row(column, label), nos::WidgetType::Button, name);
    widgets.set_size(button, 132.0f, 0.0f);
    widgets.set_padding(button, 6.0f, 1.0f, 6.0f, 1.0f);
    widgets.set_alignment(button, nos::Align::Start, nos::Align::Centre);
    nos::Entity text = widgets.add(button, nos::WidgetType::Text, name + "Quality");
    widgets.set_font(text, "", 16.0f);
    widgets.set_colour(text, bone);
    widgets.on_clicked(button, std::move(clicked));
    return text;
}

void ScreenOptions::open_menu() {
    open = true;
    listening = -1;
    show_settings();
    show_keys();
    widgets.set_visible(menu, true);
    widgets.set_visible(sound_shown ? sound_panel : controls_panel, true);
    // The game waits (Unreal: SetGamePaused), the mouse for the menu, the keys
    // for nothing else (SetInputMode UI only).
    world.set_paused(true);
    input.set_mode(nos::InputMode::Widgets);
    input.set_mouse_cursor_visible(true);
}

void ScreenOptions::on_event(const std::string& name, nos::Entity from) {
    if (name != "open" || open) return;
    opener = from;
    open_menu();
}

void ScreenOptions::close_menu() {
    open = false;
    listening = -1;
    widgets.set_visible(menu, false);
    widgets.set_visible(sound_shown ? sound_panel : controls_panel, false);
    if (opener) {
        // Back to the menu that opened it, which keeps the game paused and the mouse.
        nos::Entity back_to = opener;
        opener = nos::Entity();
        events.send(back_to, "options_closed");
        return;
    }
    input.set_mouse_cursor_visible(false);
    input.set_mode(nos::InputMode::Game);
    world.set_paused(false);
}

void ScreenOptions::show_settings() {
    widgets.set_checked(full_screen, settings.window_mode() != nos::WindowMode::Windowed);
    widgets.set_checked(vsync, settings.vsync_enabled());
    widgets.set_value(render_scale, settings.render_scale());
    float limit = settings.frame_rate_limit();
    widgets.set_text(fps_limit, limit > 0.0f ? std::to_string(static_cast<int>(std::lround(limit))) : "");
    for (const Volume& volume : volume_list) {
        if (!volume.slider) continue;
        widgets.set_value(volume.slider, volume.every_sound ? settings.master_volume() : settings.sound_group_volume(volume.group));
    }
    if (mouse_speed) widgets.set_value(mouse_speed, settings.number(mouse_speed_setting, 1.0f));
    if (invert_mouse) widgets.set_checked(invert_mouse, settings.flag(invert_mouse_setting, false));
    const char* material_names[] = {"LOW", "MEDIUM", "HIGH"};
    widgets.set_text(materials_text, material_names[static_cast<uint32_t>(settings.material_quality()) % 3]);
    if (per_pixel_options) {
        const char* names[] = {"OFF", "LOW", "MEDIUM", "HIGH"};
        widgets.set_checked(tone_mapping, settings.tone_mapping_enabled());
        widgets.set_text(bloom_text, names[static_cast<uint32_t>(settings.bloom_quality())]);
        widgets.set_text(occlusion_text, names[static_cast<uint32_t>(settings.ambient_occlusion_quality())]);
        widgets.set_text(fog_text, names[static_cast<uint32_t>(settings.volumetric_fog_quality())]);
    }
}

namespace {
/// Off, Low, Medium, High, then Off again.
nos::EffectQuality after(nos::EffectQuality quality) {
    return static_cast<nos::EffectQuality>((static_cast<uint32_t>(quality) + 1) % 4);
}
}  // namespace

void ScreenOptions::next_bloom_quality() {
    settings.set_bloom_quality(after(settings.bloom_quality()));
    settings.apply();
    show_settings();
}

void ScreenOptions::next_occlusion_quality() {
    settings.set_ambient_occlusion_quality(after(settings.ambient_occlusion_quality()));
    settings.apply();
    show_settings();
}

void ScreenOptions::next_fog_quality() {
    settings.set_volumetric_fog_quality(after(settings.volumetric_fog_quality()));
    settings.apply();
    show_settings();
}

void ScreenOptions::next_material_quality() {
    // Low, Medium, High, then Low again.
    uint32_t next = (static_cast<uint32_t>(settings.material_quality()) + 1) % 3;
    settings.set_material_quality(static_cast<nos::MaterialQuality>(next));
    settings.apply();
    show_settings();
}

void ScreenOptions::use_fps_limit(const std::string& typed) {
    char* end = nullptr;
    float limit = std::strtof(typed.c_str(), &end);
    if (typed.empty()) limit = 0.0f;
    else if (end == typed.c_str() || *end != '\0' || limit < 0.0f) limit = settings.frame_rate_limit();  // not a number: as it was
    settings.set_frame_rate_limit(limit);
    settings.apply();
    show_settings();
}

std::vector<nos::UVec2> ScreenOptions::window_sizes() {
    nos::UVec2 desktop = settings.desktop_resolution();
    std::vector<nos::UVec2> sizes;
    for (nos::UVec2 size : settings.supported_resolutions()) {
        if (size.x < desktop.x && size.y < desktop.y) sizes.push_back(size);
    }
    if (sizes.empty()) sizes = {{1280, 720}, {1600, 900}, {1920, 1080}};
    return sizes;
}

void ScreenOptions::use_window_size(nos::UVec2 size) {
    settings.set_screen_resolution(size);
    settings.set_window_mode(nos::WindowMode::Windowed);
    settings.apply();
    widgets.set_checked(full_screen, false);
    log.info("Window " + std::to_string(size.x) + " x " + std::to_string(size.y));
}

void ScreenOptions::next_render_scale() {
    std::vector<float> list;
    std::istringstream in(scales);
    for (float scale; in >> scale;) list.push_back(scale);
    if (list.empty()) return;
    // The one after the closest to what's chosen now.
    float now = settings.render_scale();
    size_t closest = 0;
    for (size_t i = 1; i < list.size(); i++) {
        if (std::abs(list[i] - now) < std::abs(list[closest] - now)) closest = i;
    }
    settings.set_render_scale(list[(closest + 1) % list.size()]);
    settings.apply();
    std::ostringstream said;
    said << "Render scale " << settings.render_scale();
    log.info(said.str());
}

void ScreenOptions::next_window_size() {
    std::vector<nos::UVec2> sizes = window_sizes();
    nos::UVec2 now = settings.screen_resolution();
    nos::UVec2 next = sizes.front();
    for (nos::UVec2 size : sizes) {
        if (size.x * size.y > now.x * now.y) {
            next = size;
            break;
        }
    }
    use_window_size(next);
}
