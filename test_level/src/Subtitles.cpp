#include "Subtitles.h"

void Subtitles::on_begin() {
    // In front of the other widgets over the view (a zone's line, the hands' prompt).
    root_ = widgets.add(widgets.create_on_screen(5), nos::WidgetType::Canvas, "Subtitles");
    widgets.set_anchor(root_, nos::Anchor::Stretch);
    line_ = widgets.add(root_, nos::WidgetType::Text, "Subtitle");
    widgets.set_anchor(line_, nos::Anchor::Bottom);
    widgets.set_position(line_, 0.0f, -from_bottom);
    widgets.set_font(line_, "", text_size);
    // Pale yellow on a black edge, readable on anything behind it.
    widgets.set_colour(line_, {0.96f, 0.94f, 0.78f});
    widgets.set_outline(line_, 1.0f);
    widgets.set_shadow(line_, 1.0f, 1.0f, {0.0f, 0.0f, 0.0f, 0.6f});
    widgets.set_text_alignment(line_, nos::Align::Centre);
    widgets.set_visible(line_, false);
    voice_ = nos::Entity();
    left_ = 0.0f;
}

void Subtitles::on_subtitle(const nos::Subtitle& subtitle) {
    if (subtitle.text.empty()) {
        // Its voice stopped before the line's end: only that voice's line goes.
        if (left_ > 0.0f && subtitle.voice == voice_) take_off();
        return;
    }
    // Fades in, or takes the place of the one shown at once.
    if (left_ <= 0.0f) widgets.play_fade(line_, 0.0f, 1.0f, fade_seconds);
    widgets.set_text(line_, subtitle.text);
    widgets.set_visible(line_, true);
    voice_ = subtitle.voice;
    left_ = subtitle.seconds;
}

void Subtitles::on_tick(float dt) {
    // Nothing over a screen that has the game paused; its time waits.
    bool waits = world.is_paused();
    widgets.set_visible(root_, !waits);
    if (waits || left_ <= 0.0f) return;
    left_ -= dt;
    if (left_ <= 0.0f) take_off();
}

void Subtitles::take_off() {
    left_ = 0.0f;
    widgets.stop_animations(line_);
    widgets.set_visible(line_, false);
}
