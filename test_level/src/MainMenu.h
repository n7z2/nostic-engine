#pragma once
#include <nos/actor.hpp>

#include <functional>
#include <string>
#include <vector>

/// The Apartment's main menu, in a level of its own (levels/MainMenu.level.ron): the
/// game's name over a placed camera's view, and START, CONTINUE, OPTIONS, CREDITS and
/// QUIT.
///
/// - START begins a new game: the game's values cleared (game.clear), `first_level`
///   opened (world.load_level), with the loading screen (LoadingScreen).
/// - CONTINUE, there only once `save_slot` holds a save (saves.exists): the save is
///   loaded (saves.load) and the level it was made in opened; the SaveSlot there puts
///   the player back where they saved, the Inventory takes what they carried again,
///   the intro doesn't play again (Cutscene's seen_flag).
/// - OPTIONS opens the screen options (`options`, a ScreenOptions object, sent "open"),
///   which tell this "options_closed" as they close.
/// - CREDITS, there only with `credits` set, plays the credits (a Credits object, sent
///   "open"), which tell this "credits_closed" as they end.
/// - QUIT ends the game (world.quit; in the editor's Play it stops Play).
///
/// While it shows, the mouse works the menu and the game reads no keys (input mode
/// Widgets); the mapping contexts in `contexts_off` are off too (the options' Tab: they
/// open from OPTIONS here). A level opened from it starts with the project's contexts
/// again. Written from general engine functions (widgets,
/// camera.see_through, world.load_level / quit, saves, game): the engine has no menu
/// of its own. Unreal: a main menu level whose widget's buttons call OpenLevel and
/// QuitGame.
class MainMenu : public nos::Actor {
public:
    static constexpr bool ticks = false;

    /// The game's name, over the menu.
    std::string title = "THE APARTMENT";
    /// The level START opens. Unreal: the level a menu's New Game opens.
    std::string first_level;
    /// The slot CONTINUE loads (the levels' SaveSlot saves in it).
    std::string save_slot = "Apartment";
    /// The placed camera the menu is seen through; none for the player's own view.
    nos::Entity view;
    /// The ScreenOptions object OPTIONS opens.
    nos::Entity options;
    /// The Credits object CREDITS plays; none for no CREDITS.
    nos::Entity credits;
    /// The mapping contexts turned off while it shows.
    std::vector<std::string> contexts_off = {"Player", "Hands", "Flashlight", "Inventory", "ScreenOptions"};

    static void fields(nos::Fields<MainMenu>& f) {
        f.add("title", &MainMenu::title);
        f.add("first_level", &MainMenu::first_level).asset(nos::AssetKind::Level);
        f.add("save_slot", &MainMenu::save_slot);
        f.add("view", &MainMenu::view);
        f.add("options", &MainMenu::options);
        f.add("credits", &MainMenu::credits);
        f.add("contexts_off", &MainMenu::contexts_off);
    }

    static void answers(nos::EventList& e) {
        e.add("options_closed", "The screen options it opened closed: the menu shows again");
        e.add("credits_closed", "The credits it played ended: the menu shows again");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;

private:
    nos::Entity menu;
    nos::Entity continue_button;

    nos::Entity add_button(nos::Entity column, const std::string& name, const std::string& words, std::function<void()> clicked);
    void start();
    void go_on();
    void open_options();
    void play_credits();
};
