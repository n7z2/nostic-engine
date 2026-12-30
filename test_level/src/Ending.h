#pragma once
#include <nos/actor.hpp>

#include <string>
#include <vector>

/// The game's ending, played once it's sent "play" (an EventZone's tell, where the
/// story ends): the player's controls stop, the screen fades to black, the game
/// pauses, `lines` show one under the other and fade, the credits (`credits`, a
/// Credits object) play, and `next_level` opens (none: the project's start level).
/// Each step is a field, so where it ends, what it says and where it goes are the
/// level's. The `ending` console command plays it at once, to try it.
///
/// Written from general engine functions (widgets, input contexts and modes,
/// world.set_paused, events, world.load_level): the engine has no ending of its
/// own. Unreal: a level's ending fading the camera out, showing a widget, then
/// OpenLevel.
class Ending : public nos::Actor {
public:
    /// It goes on while it has the game paused.
    static constexpr bool ticks_when_paused = true;

    /// The words shown on the black screen, a line each.
    std::vector<std::string> lines = {"THE END"};
    /// Seconds the screen takes to fade to black.
    float fade_seconds = 2.0f;
    /// Seconds the lines stay, once faded in.
    float lines_seconds = 4.0f;
    /// Seconds the lines take to fade in, and to fade out.
    float lines_fade_seconds = 1.0f;
    /// The Credits object played after the lines; none to go straight on.
    nos::Entity credits;
    /// The level opened at the end: the main menu's. None: the project's start level.
    std::string next_level;
    /// The mapping contexts turned off as it begins: the player's controls and the
    /// screens they open.
    std::vector<std::string> contexts_off = {"Player", "Hands", "Flashlight", "Inventory", "ScreenOptions", "PauseMenu"};

    static void fields(nos::Fields<Ending>& f) {
        f.add("lines", &Ending::lines);
        f.add("fade_seconds", &Ending::fade_seconds).units(nos::Unit::Seconds).clamp_min(0);
        f.add("lines_seconds", &Ending::lines_seconds).units(nos::Unit::Seconds).clamp_min(0);
        f.add("lines_fade_seconds", &Ending::lines_fade_seconds).units(nos::Unit::Seconds).clamp_min(0);
        f.add("credits", &Ending::credits);
        f.add("next_level", &Ending::next_level).asset(nos::AssetKind::Level);
        f.add("contexts_off", &Ending::contexts_off);
    }

    static void answers(nos::EventList& e) {
        e.add("play", "Plays the ending: the fade, the lines, the credits, then the next level");
        e.add("credits_closed", "The credits it played ended: the next level opens");
    }

    void on_begin() override;
    void on_tick(float dt) override;
    void on_event(const std::string& name, nos::Entity from) override;

private:
    enum class Step { Waiting, FadingOut, Lines, LinesFading, Credits, Done };

    void play();
    void go_on();

    Step step = Step::Waiting;
    /// Seconds into the step.
    float time = 0.0f;
    nos::Entity root;
    nos::Entity black;
    nos::Entity words;
};
