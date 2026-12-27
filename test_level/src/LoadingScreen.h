#pragma once
#include <nos/actor.hpp>

/// The Apartment's loading screen: dark, "LOADING" and a bar filling as the next
/// level's files are read, over everything while a level opened from game code loads
/// (world.load_level), gone once its play begins. Put one in every level a menu opens
/// (the main menu's and the Apartment's): the first to begin is kept across levels
/// (world.keep_across_levels) and shows the screen; one that begins in a later level
/// while another is kept removes itself, so there's only ever one.
///
/// Written from general engine functions (world.keep_across_levels,
/// is_loading_level, level_loading_progress, widgets): the engine draws no loading
/// screen of its own. Unreal: a loading screen widget shown by the game instance while
/// a map loads (Lyra's loading screen manager).
class LoadingScreen : public nos::Actor {
public:
    /// It shows while a menu has the game paused too.
    static constexpr bool ticks_when_paused = true;

    /// What it says.
    std::string text = "LOADING";
    /// Seconds it takes to fade out once the level has begun.
    float fade_seconds = 0.4f;

    static void fields(nos::Fields<LoadingScreen>& f) {
        f.add("text", &LoadingScreen::text);
        f.add("fade_seconds", &LoadingScreen::fade_seconds).units(nos::Unit::Seconds).clamp_min(0);
    }

    void on_begin() override;
    void on_tick(float dt) override;

private:
    nos::Entity root;
    nos::Entity back;
    nos::Entity bar;
    /// Shown now, for a level that's loading.
    bool shown = false;
    /// Fading out after a level began.
    bool fading = false;
};
