#pragma once
#include <nos/actor.hpp>

/// The Apartment's subtitles: every line the engine tells (on_subtitle: a voice
/// line's, a sound with subtitle lines in its import settings, or a sequence's own
/// line) written across the bottom of the screen for its seconds, pale on a black
/// edge as a PS2 game wrote them, low enough to sit in a cutscene's letterbox bar.
/// Put it on an object of the level (an Empty with this class); the engine shows
/// none itself.
///
/// A line with no text takes the line of its voice off before its time (the voice
/// was stopped); a new line takes the place of the one shown. Hidden while a screen
/// has the game paused, its time waiting.
///
/// Written from general engine functions (on_subtitle, widgets.create_on_screen /
/// add / set_text / set_outline / set_visible / play_fade): the engine has no
/// subtitles widget.
class Subtitles : public nos::Actor {
public:
    /// To hide its line while a screen has the game paused.
    static constexpr bool ticks_when_paused = true;

    /// The letters' height, in pixels of a 480-line picture.
    float text_size = 20.0f;
    /// How far the line's foot is above the bottom of the screen, in pixels of a
    /// 480-line picture.
    float from_bottom = 22.0f;
    /// Seconds a line takes to fade in; one that follows another takes its place at once.
    float fade_seconds = 0.15f;

    static void fields(nos::Fields<Subtitles>& f) {
        f.add("text_size", &Subtitles::text_size).units(nos::Unit::Pixels).clamp_min(1);
        f.add("from_bottom", &Subtitles::from_bottom).units(nos::Unit::Pixels);
        f.add("fade_seconds", &Subtitles::fade_seconds).units(nos::Unit::Seconds).clamp_min(0);
    }

    void on_begin() override;
    void on_tick(float dt) override;
    void on_subtitle(const nos::Subtitle& subtitle) override;

private:
    /// Takes the line off the screen.
    void take_off();
    /// Its widget and the line in it.
    nos::Entity root_;
    nos::Entity line_;
    /// The voice of the line shown (none for a sequence's own), and how long it's left.
    nos::Entity voice_;
    float left_ = 0.0f;
};
