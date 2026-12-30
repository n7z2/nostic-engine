#include "MainMenu.h"

#include "SaveSlot.h"

namespace {
const nos::Colour bone{0.92f, 0.92f, 0.88f};
const nos::Colour faded{0.45f, 0.45f, 0.43f};
const nos::Colour clear{0.0f, 0.0f, 0.0f, 0.0f};
}  // namespace

void MainMenu::on_begin() {
    if (view) camera.see_through(view);
    for (const std::string& context : contexts_off) input.remove_context(context);
    input.set_mode(nos::InputMode::Widgets);
    input.set_mouse_cursor_visible(true);

    // At the bottom left, over the room.
    menu = widgets.add(widgets.create_on_screen(10), nos::WidgetType::Column, "Main Menu");
    widgets.set_anchor(menu, nos::Anchor::BottomLeft);
    widgets.set_position(menu, 48.0f, -48.0f);
    widgets.set_gap(menu, 0.0f, 2.0f);
    nos::Entity name = widgets.add(menu, nos::WidgetType::Text, "Title");
    widgets.set_font(name, "", 32.0f);
    widgets.set_colour(name, bone);
    widgets.set_shadow(name, 2.0f, 2.0f);
    widgets.set_text(name, title);
    nos::Entity gap = widgets.add(menu, nos::WidgetType::Spacer, "Title Gap");
    widgets.set_size(gap, 0.0f, 18.0f);

    add_button(menu, "Start", "START", [this] { start(); });
    continue_button = add_button(menu, "Continue", "CONTINUE", [this] { go_on(); });
    if (!saves.exists(save_slot)) {
        // Nothing to go on with: shown faded, and a click does nothing.
        widgets.set_colour(widgets.find(continue_button, "Continue Text"), faded);
        widgets.set_button_colours(continue_button, clear, clear, clear);
    }
    add_button(menu, "Open Options", "OPTIONS", [this] { open_options(); });
    if (credits) add_button(menu, "Credits", "CREDITS", [this] { play_credits(); });
    add_button(menu, "Quit", "QUIT", [this] { world.quit(); });
}

nos::Entity MainMenu::add_button(nos::Entity column, const std::string& name, const std::string& words, std::function<void()> clicked) {
    nos::Entity button = widgets.add(column, nos::WidgetType::Button, name);
    widgets.set_alignment(button, nos::Align::Start, nos::Align::Start);
    widgets.set_padding(button, 6.0f, 2.0f, 6.0f, 2.0f);
    // Plain words, lit under the mouse.
    widgets.set_button_colours(button, clear, {0.6f, 0.12f, 0.1f, 0.8f}, {0.35f, 0.08f, 0.06f, 0.9f});
    widgets.set_edge(button, 0.0f, clear);
    nos::Entity text = widgets.add(button, nos::WidgetType::Text, name + " Text");
    widgets.set_font(text, "", 18.0f);
    widgets.set_colour(text, bone);
    widgets.set_text(text, words);
    widgets.on_clicked(button, std::move(clicked));
    return button;
}

void MainMenu::start() {
    if (first_level.empty()) {
        log.warning("MainMenu: no first level to start");
        return;
    }
    // A new game: nothing of an earlier one.
    game.clear();
    world.load_level(first_level);
}

void MainMenu::go_on() {
    if (!saves.load(save_slot)) return;
    std::string level = game.text(SaveSlot::saved_level);
    if (level.empty()) level = first_level;
    game.set_flag(SaveSlot::continuing);
    world.load_level(level);
}

void MainMenu::open_options() {
    if (!options) return;
    widgets.set_visible(menu, false);
    events.send(options, "open");
}

void MainMenu::play_credits() {
    widgets.set_visible(menu, false);
    events.send(credits, "open");
}

void MainMenu::on_event(const std::string& name, nos::Entity) {
    if (name == "options_closed") {
        // The options paused the game while they were open; the menu's level goes on.
        world.set_paused(false);
        widgets.set_visible(menu, true);
    } else if (name == "credits_closed") {
        widgets.set_visible(menu, true);
    }
}
