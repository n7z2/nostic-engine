#include "Ending.h"

namespace {
const nos::Colour bone{0.92f, 0.92f, 0.88f};
}  // namespace

void Ending::on_begin() {
    step = Step::Waiting;
    console.add_command("ending", "Plays the level's ending now: the fade, its lines, the credits, then the next level",
                        [this](const std::vector<std::string>&) { play(); });
}

void Ending::play() {
    if (step != Step::Waiting) return;
    step = Step::FadingOut;
    time = 0.0f;
    // The player stands still and opens nothing; the mouse works no screen.
    for (const std::string& context : contexts_off) input.remove_context(context);
    input.set_mode(nos::InputMode::Widgets);
    input.set_mouse_cursor_visible(false);

    // Over the game's screens (the HUD, a line shown), under the credits.
    root = widgets.create_on_screen(55);
    black = widgets.add(root, nos::WidgetType::Box, "Ending");
    widgets.set_anchor(black, nos::Anchor::Stretch);
    widgets.set_colour(black, {0.0f, 0.0f, 0.0f, 1.0f});
    words = widgets.add(black, nos::WidgetType::Column, "Ending Lines");
    widgets.set_alignment(words, nos::Align::Centre, nos::Align::Centre);
    widgets.set_gap(words, 0.0f, 12.0f);
    for (const std::string& line : lines) {
        nos::Entity text = widgets.add(words, nos::WidgetType::Text, "Ending Line");
        widgets.set_font(text, "", 20.0f);
        widgets.set_colour(text, bone);
        widgets.set_shadow(text, 2.0f, 2.0f);
        widgets.set_alignment(text, nos::Align::Centre, nos::Align::Start);
        widgets.set_text(text, line);
    }
    widgets.set_opacity(words, 0.0f);
    widgets.play_fade(black, 0.0f, 1.0f, fade_seconds);
}

void Ending::on_tick(float dt) {
    if (step == Step::Waiting || step == Step::Credits || step == Step::Done) return;
    time += dt;
    if (step == Step::FadingOut && time >= fade_seconds) {
        // Black: the world stands still behind it.
        world.set_paused(true);
        step = Step::Lines;
        time = 0.0f;
        widgets.play_fade(words, 0.0f, 1.0f, lines_fade_seconds);
    } else if (step == Step::Lines && time >= lines_fade_seconds + lines_seconds) {
        step = Step::LinesFading;
        time = 0.0f;
        widgets.play_fade(words, 1.0f, 0.0f, lines_fade_seconds);
    } else if (step == Step::LinesFading && time >= lines_fade_seconds) {
        if (credits) {
            step = Step::Credits;
            events.send(credits, "open");
        } else {
            go_on();
        }
    }
}

void Ending::go_on() {
    step = Step::Done;
    std::string level = next_level.empty() ? world.start_level() : next_level;
    if (level.empty() || !world.load_level(level)) {
        log.warning("Ending: no level to go on to (\"" + level + "\"): the game ends");
        world.quit();
    }
}

void Ending::on_event(const std::string& name, nos::Entity) {
    if (name == "play") play();
    else if (name == "credits_closed" && step == Step::Credits) go_on();
}
