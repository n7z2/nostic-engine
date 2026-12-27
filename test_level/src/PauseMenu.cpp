#include "PauseMenu.h"

#include <algorithm>

namespace {
const char* const context = "PauseMenu";
const char* const action = "Pause";
const nos::Colour bone{0.92f, 0.92f, 0.88f};
const nos::Colour clear{0.0f, 0.0f, 0.0f, 0.0f};
}  // namespace

void PauseMenu::on_begin() {
    open = in_options = was_paused = false;
    input.add_context(context);
    if (!key.empty() && input.keys_for_action(action).empty() && !input.bind_key(context, action, key)) {
        log.warning("PauseMenu: no key is called \"" + key + "\"");
    }
    // Over the game's screens, under the options and the loading screen.
    screen = widgets.add(widgets.create_on_screen(8), nos::WidgetType::Box, "Pause Menu");
    widgets.set_anchor(screen, nos::Anchor::Stretch);
    widgets.set_colour(screen, {0.0f, 0.0f, 0.0f, 0.7f});
    column = widgets.add(screen, nos::WidgetType::Column, "Pause Column");
    widgets.set_alignment(column, nos::Align::Centre, nos::Align::Centre);
    widgets.set_gap(column, 0.0f, 6.0f);
    nos::Entity title = widgets.add(column, nos::WidgetType::Text, "Paused");
    widgets.set_font(title, "", 24.0f);
    widgets.set_colour(title, bone);
    widgets.set_alignment(title, nos::Align::Centre, nos::Align::Start);
    widgets.set_text(title, "PAUSED");
    nos::Entity gap = widgets.add(column, nos::WidgetType::Spacer, "Paused Gap");
    widgets.set_size(gap, 0.0f, 10.0f);
    add_button("Resume", "RESUME", [this] { resume(); });
    add_button("Open Options", "OPTIONS", [this] { open_options(); });
    add_button("Main Menu", "MAIN MENU", [this] {
        if (main_menu_level.empty()) log.warning("PauseMenu: no main menu level to open");
        else world.load_level(main_menu_level);
    });
    add_button("Quit", "QUIT", [this] { world.quit(); });
    widgets.set_visible(screen, false);
    if (start_open) show();
}

nos::Entity PauseMenu::add_button(const std::string& name, const std::string& words, std::function<void()> clicked) {
    nos::Entity button = widgets.add(column, nos::WidgetType::Button, name);
    widgets.set_alignment(button, nos::Align::Centre, nos::Align::Start);
    widgets.set_padding(button, 8.0f, 2.0f, 8.0f, 2.0f);
    widgets.set_button_colours(button, clear, {0.6f, 0.12f, 0.1f, 0.8f}, {0.35f, 0.08f, 0.06f, 0.9f});
    widgets.set_edge(button, 0.0f, clear);
    nos::Entity text = widgets.add(button, nos::WidgetType::Text, name + " Text");
    widgets.set_font(text, "", 16.0f);
    widgets.set_colour(text, bone);
    widgets.set_text(text, words);
    widgets.on_clicked(button, std::move(clicked));
    return button;
}

void PauseMenu::on_tick(float) {
    if (open) {
        // The key again goes on (a screen reads the keys pressed in the Widgets mode).
        std::vector<std::string> pressed = input.keys_just_pressed();
        std::vector<std::string> keys = input.keys_for_action(action);
        bool again = std::any_of(keys.begin(), keys.end(), [&](const std::string& k) {
            return std::find(pressed.begin(), pressed.end(), k) != pressed.end();
        });
        if (again && !in_options) resume();
        return;
    }
    bool paused = world.is_paused();
    if (!paused && !was_paused && input.action_started(action)) show();
    was_paused = world.is_paused();
}

void PauseMenu::show() {
    open = true;
    in_options = false;
    widgets.set_visible(screen, true);
    widgets.set_visible(column, true);
    world.set_paused(true);
    input.set_mode(nos::InputMode::Widgets);
    input.set_mouse_cursor_visible(true);
}

void PauseMenu::resume() {
    open = false;
    widgets.set_visible(screen, false);
    input.set_mouse_cursor_visible(false);
    input.set_mode(nos::InputMode::Game);
    // The key that closed it counts for the game once it's pressed again.
    input.release_held_keys();
    world.set_paused(false);
    was_paused = true;
}

void PauseMenu::open_options() {
    if (!options) return;
    in_options = true;
    widgets.set_visible(column, false);
    events.send(options, "open");
}

void PauseMenu::on_event(const std::string& name, nos::Entity) {
    if (name == "open" && !open) show();
    else if (name == "options_closed" && open) {
        in_options = false;
        widgets.set_visible(column, true);
    }
}
