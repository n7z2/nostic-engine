#pragma once
#include <nos/actor.hpp>

#include <functional>
#include <string>

/// The Apartment's pause menu: the action "Pause" (`key`, Escape) pauses the game and
/// shows RESUME, OPTIONS, MAIN MENU and QUIT over the dimmed view.
///
/// - RESUME (or the key again) goes on with the game.
/// - OPTIONS opens the screen options (`options`, a ScreenOptions object, sent "open"),
///   which tell this "options_closed" as they close: the pause menu shows again.
/// - MAIN MENU opens `main_menu_level` (world.load_level), with the loading screen.
/// - QUIT ends the game (world.quit; in the editor's Play it stops Play, and Escape stops
///   Play there before the game sees it: give `key` another key to try it there).
///
/// It opens only when no other screen has the game paused (the Inventory's, the
/// options'), also not on the press that closed one. While it's open the mouse works
/// the menu and the game reads no keys (input mode Widgets). Its key is the action
/// "Pause" in a mapping context of its own, "PauseMenu", bound to `key` as play starts
/// if the project binds no key to it. Written from general engine functions
/// (world.set_paused, input, widgets, world.load_level / quit). Unreal: a pause menu
/// widget calling SetGamePaused, OpenLevel and QuitGame.
class PauseMenu : public nos::Actor {
public:
    static constexpr bool ticks_when_paused = true;

    /// The key that pauses, unless the project binds "Pause".
    std::string key = "Escape";
    /// The level MAIN MENU opens.
    std::string main_menu_level;
    /// The ScreenOptions object OPTIONS opens.
    nos::Entity options;
    /// Open as play starts (to see it).
    bool start_open = false;

    static void fields(nos::Fields<PauseMenu>& f) {
        f.add("key", &PauseMenu::key);
        f.add("main_menu_level", &PauseMenu::main_menu_level).asset(nos::AssetKind::Level);
        f.add("options", &PauseMenu::options);
        f.add("start_open", &PauseMenu::start_open);
    }

    static void answers(nos::EventList& e) {
        e.add("open", "Pauses the game and shows the menu");
        e.add("options_closed", "The screen options it opened closed: the menu shows again");
    }

    void on_begin() override;
    void on_tick(float dt) override;
    void on_event(const std::string& name, nos::Entity from) override;

    /// Showing (with the options over it, too).
    bool is_open() const { return open; }

private:
    nos::Entity screen;
    nos::Entity column;
    bool open = false;
    /// The options it opened are over it.
    bool in_options = false;
    /// The game was paused last frame: a key that closed another screen doesn't open this.
    bool was_paused = false;

    nos::Entity add_button(const std::string& name, const std::string& words, std::function<void()> clicked);
    void show();
    void resume();
    void open_options();
};
