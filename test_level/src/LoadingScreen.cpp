#include "LoadingScreen.h"

namespace {
const char* const tag = "LoadingScreen";
const nos::Colour bone{0.92f, 0.92f, 0.88f};
}  // namespace

void LoadingScreen::on_begin() {
    // One is kept from an earlier level: that one shows the screen.
    for (nos::Entity other : world.all_with_tag(tag)) {
        if (other != self && world.is_kept_across_levels(other)) {
            world.despawn(self);
            return;
        }
    }
    tags.add(self, tag);
    world.keep_across_levels(self, true);

    // Over every other screen of the game.
    root = widgets.create_on_screen(100);
    back = widgets.add(root, nos::WidgetType::Box, "Loading");
    widgets.set_anchor(back, nos::Anchor::Stretch);
    widgets.set_colour(back, {0.0f, 0.0f, 0.0f, 1.0f});
    nos::Entity column = widgets.add(back, nos::WidgetType::Column, "Loading Column");
    widgets.set_alignment(column, nos::Align::End, nos::Align::End);
    widgets.set_padding(column, 0.0f, 0.0f, 36.0f, 28.0f);
    widgets.set_gap(column, 0.0f, 6.0f);
    nos::Entity words = widgets.add(column, nos::WidgetType::Text, "Loading Text");
    widgets.set_font(words, "", 16.0f);
    widgets.set_colour(words, bone);
    widgets.set_text(words, text);
    widgets.set_alignment(words, nos::Align::End, nos::Align::Start);
    bar = widgets.add(column, nos::WidgetType::ProgressBar, "Loading Bar");
    widgets.set_size(bar, 120.0f, 3.0f);
    widgets.set_alignment(bar, nos::Align::End, nos::Align::Start);
    widgets.set_colour(bar, bone);
    widgets.set_visible(back, false);
}

void LoadingScreen::on_tick(float) {
    if (!back) return;
    bool loading = world.is_loading_level();
    if (loading) {
        widgets.set_progress(bar, world.level_loading_progress());
        if (!shown) {
            widgets.stop_animations(back);
            widgets.set_opacity(back, 1.0f);
            widgets.set_visible(back, true);
            shown = true;
        }
        return;
    }
    if (shown) {
        // The level has begun: the screen fades away over it.
        shown = false;
        fading = fade_seconds > 0.0f;
        widgets.set_progress(bar, 1.0f);
        if (fading) widgets.play_fade(back, 1.0f, 0.0f, fade_seconds);
        else widgets.set_visible(back, false);
    } else if (fading && !widgets.is_animating(back)) {
        fading = false;
        widgets.set_visible(back, false);
    }
}
