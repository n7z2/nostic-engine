#pragma once
#include <nos/actor.hpp>

/// The writing over a Security Camera's picture, on the camera it's on (its
/// actor class), on every TV tuned to it: `label` at the top left, a blinking
/// red dot and "REC" at the top right, the clock (running from `start`,
/// "HH:MM:SS") and `date` at the bottom left, and a red warning, `text`,
/// blinking at the bottom right. Sizes are in pixels of a 480-line picture.
/// The tape look itself is the camera's own (its Post Process Materials, in
/// Details); `look` puts one on from code instead, while playing; `band`
/// draws a widget material over the whole picture, under the writing (a
/// tracking band rolling down it).
class CctvOverlay : public nos::Actor {
public:
    /// A screen effect put on the camera from code when play starts, with its
    /// `noise` and `colour`; empty for none (the camera's own look stays).
    std::string look;
    /// Snow in the picture, 0 to 1.
    float noise = 0.45f;
    /// 0 is black and white, 1 full colour.
    float colour = 0.15f;
    /// A widget material over the whole picture, under the writing; empty
    /// for none.
    std::string band;
    /// At the top left.
    std::string label = "CAM 1";
    /// Where the clock starts, "HH:MM:SS"; empty for no clock.
    std::string start = "03:14:00";
    /// Under the clock.
    std::string date = "12-12-1999";
    /// The warning shown.
    std::string text = "MOTION";
    /// From one blink to the next.
    float blink_every = 0.8f;

    static void fields(nos::Fields<CctvOverlay>& f) {
        f.add("look", &CctvOverlay::look).asset(nos::AssetKind::Shader);
        f.add("noise", &CctvOverlay::noise).clamp_min(0).clamp_max(1);
        f.add("colour", &CctvOverlay::colour).clamp_min(0).clamp_max(1);
        f.add("band", &CctvOverlay::band).asset(nos::AssetKind::Material);
        f.add("label", &CctvOverlay::label);
        f.add("start", &CctvOverlay::start);
        f.add("date", &CctvOverlay::date);
        f.add("text", &CctvOverlay::text);
        f.add("blink_every", &CctvOverlay::blink_every).units(nos::Unit::Seconds).clamp_min(0.05);
    }

    void on_begin() override;
    void on_tick(float dt) override;

private:
    /// The clock's text; none without a start.
    nos::Entity clock;
    float seconds = 0.0f;
    long showing = -1;

    /// Writing in the camera's look, in `parent`.
    nos::Entity add_text(nos::Entity parent, const std::string& name, const std::string& words);
    void add_warning(nos::Entity root);
};
