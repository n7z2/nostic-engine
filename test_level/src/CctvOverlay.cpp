#include "CctvOverlay.h"

#include <cstdio>

namespace {
const nos::Colour bone{0.95f, 0.95f, 0.9f};
}

void CctvOverlay::on_begin() {
    nos::Entity root = widgets.create_on_camera(self);
    if (!root) {
        log.warning("CctvOverlay: put it on a Security Camera");
        return;
    }
    if (!look.empty() && screen.add_effect(self, look)) {
        screen.set_effect_value(self, look, "noise", noise);
        screen.set_effect_value(self, look, "colour", colour);
    }

    // Under the writing: added first.
    if (!band.empty()) {
        nos::Entity over = widgets.add(root, nos::WidgetType::Image, "Band");
        widgets.set_anchor(over, nos::Anchor::Stretch);
        widgets.set_image(over, band);
    }

    nos::Entity name = add_text(root, "Label", label);
    widgets.set_anchor(name, nos::Anchor::TopLeft);
    widgets.set_position(name, 22.0f, 22.0f);

    // The red dot blinks while recording.
    nos::Entity rec = widgets.add(root, nos::WidgetType::Row, "Rec");
    widgets.set_anchor(rec, nos::Anchor::TopRight);
    widgets.set_position(rec, -22.0f, 22.0f);
    widgets.set_gap(rec, 8.0f, 0.0f);
    nos::Entity dot = widgets.add(rec, nos::WidgetType::Box, "RecDot");
    widgets.set_size(dot, 18.0f, 18.0f);
    widgets.set_alignment(dot, nos::Align::Start, nos::Align::Centre);
    widgets.set_colour(dot, {0.9f, 0.08f, 0.05f});
    widgets.set_corners(dot, 9.0f);
    widgets.play_blink(dot, 1.0f, 0.6f);
    add_text(rec, "RecText", "REC");

    nos::Entity time = widgets.add(root, nos::WidgetType::Column, "Time");
    widgets.set_anchor(time, nos::Anchor::BottomLeft);
    widgets.set_position(time, 22.0f, -22.0f);
    widgets.set_gap(time, 0.0f, 4.0f);
    int h = 0, m = 0, s = 0;
    showing = -1;
    clock = {};
    if (!start.empty()) {
        if (std::sscanf(start.c_str(), "%d:%d:%d", &h, &m, &s) < 2) {
            log.warning("start is not HH:MM:SS: " + start);
        }
        seconds = static_cast<float>(h * 3600 + m * 60 + s);
        clock = add_text(time, "Clock", "");
        on_tick(0.0f);
    }
    if (!date.empty()) {
        add_text(time, "Date", date);
    }

    add_warning(root);
}

nos::Entity CctvOverlay::add_text(nos::Entity parent, const std::string& name, const std::string& words) {
    nos::Entity line = widgets.add(parent, nos::WidgetType::Text, name);
    widgets.set_text(line, words);
    widgets.set_font(line, "", 26.0f);
    widgets.set_colour(line, bone);
    widgets.set_shadow(line, 2.0f, 2.0f);
    return line;
}

void CctvOverlay::add_warning(nos::Entity root) {
    nos::Entity warning = widgets.add(root, nos::WidgetType::Box, "Warning");
    widgets.set_anchor(warning, nos::Anchor::BottomRight);
    widgets.set_position(warning, -14.4f, -14.4f);
    widgets.set_padding(warning, 7.2f, 2.4f, 7.2f, 2.4f);
    widgets.set_colour(warning, {0.6f, 0.0f, 0.0f, 0.85f});
    widgets.set_corners(warning, 2.4f);
    nos::Entity words = widgets.add(warning, nos::WidgetType::Text, "WarningText");
    widgets.set_font(words, "", 28.8f);
    widgets.set_colour(words, {1.0f, 0.95f, 0.9f});
    widgets.set_text(words, text);
    widgets.play_blink(warning, blink_every, 0.6f);
}

void CctvOverlay::on_tick(float dt) {
    if (!clock) {
        return;
    }
    seconds += dt;
    long now = static_cast<long>(seconds) % (24 * 3600);
    if (now == showing) {
        return;
    }
    showing = now;
    char words[16];
    std::snprintf(words, sizeof words, "%02ld:%02ld:%02ld", now / 3600, now / 60 % 60, now % 60);
    // Changed in place: nothing is built again.
    widgets.set_text(clock, words);
}
