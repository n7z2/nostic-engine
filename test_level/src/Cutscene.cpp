#include "Cutscene.h"

namespace {
/// Its own mapping context and action: on only while it plays.
constexpr const char* CONTEXT = "Cutscene";
constexpr const char* SKIP = "Skip";
/// Above the project's contexts (all 0 in the Apartment), so its key is only its own.
constexpr int32_t PRIORITY = 10;
}  // namespace

void Cutscene::on_begin() {
    playing_ = false;
    player_ = nos::Entity();
    turned_off_.clear();
    hidden_ = nos::Entity();
    hint_root_ = nos::Entity();
    if (!skip_key.empty() && !input.bind_key(CONTEXT, SKIP, skip_key)) {
        log.warning("Cutscene: no key is called \"" + skip_key + "\"");
    }
    if (play_on_start && (seen_flag.empty() || !game.flag(seen_flag))) play();
}

void Cutscene::play() {
    bool again = playing_;
    if (again) {
        if (player_) sequences.stop(player_);
        player_ = nos::Entity();
    } else {
        // The player's controls off, those that were on remembered.
        for (const std::string& context : contexts_off) {
            if (!input.has_context(context)) continue;
            input.remove_context(context);
            turned_off_.push_back(context);
        }
        input.add_context(CONTEXT, PRIORITY);
        // Only the body: what it holds or has attached stays as it is.
        nos::Entity pawn = world.player_pawn();
        if (hide_player && pawn && rendering.is_visible(pawn)) {
            rendering.set_visible(pawn, false, false);
            hidden_ = pawn;
        }
    }
    playing_ = true;
    if (!seen_flag.empty()) game.set_flag(seen_flag);
    if (sequence_player) {
        // Sent "play" while it plays, it would only go on: stopped (not told as
        // finished), it starts again from its start.
        if (again) events.send(sequence_player, "stop");
        events.send(sequence_player, "play");
    } else {
        player_ = sequences.play(sequence);
        if (!player_) {
            finish();
            return;
        }
    }
    std::vector<std::string> keys = input.keys_for_action(SKIP);
    if (hint_size <= 0.0f || keys.empty() || hint_root_) return;
    // "[Space] Skip", small in the bottom right corner, in the letterbox bar.
    hint_root_ = widgets.create_on_screen(5);
    nos::Entity hint = widgets.add(hint_root_, nos::WidgetType::Text, "Skip Hint");
    widgets.set_anchor(hint, nos::Anchor::BottomRight);
    widgets.set_position(hint, -18.0f, -14.0f);
    widgets.set_font(hint, "", hint_size);
    widgets.set_colour(hint, {0.92f, 0.92f, 0.88f, 0.7f});
    widgets.set_shadow(hint, 1.0f, 1.0f);
    widgets.set_text(hint, "[" + keys.front() + "] Skip");
    widgets.play_fade(hint, 0.0f, 1.0f, 0.5f);
}

void Cutscene::skip() {
    if (!playing_) return;
    // The Sequence Player tells "finished" as it's skipped, as at its end.
    if (player_) sequences.skip_to_end(player_);
    else if (sequence_player) events.send(sequence_player, "skip");
}

void Cutscene::finish() {
    playing_ = false;
    player_ = nos::Entity();
    input.remove_context(CONTEXT);
    // As the project has them: on, at priority 0.
    for (const std::string& context : turned_off_) input.add_context(context);
    turned_off_.clear();
    if (hidden_) rendering.set_visible(hidden_, true, false);
    hidden_ = nos::Entity();
    if (hint_root_) widgets.remove(hint_root_);
    hint_root_ = nos::Entity();
}

void Cutscene::on_tick(float) {
    // Nothing over a screen that has the game paused; the sequence waits too.
    bool waits = world.is_paused();
    if (hint_root_) widgets.set_visible(hint_root_, !waits);
    if (waits || !playing_) return;
    if (input.action_started(SKIP)) skip();
}

void Cutscene::on_event(const std::string& name, nos::Entity from) {
    if (name == "play") play();
    else if (name == "skip") skip();
    // Its Sequence Player's When Finished: only from that player, while it plays through it.
    else if (name == "finished" && playing_ && !player_ && sequence_player && from == sequence_player) finish();
}

void Cutscene::on_sequence_finished(nos::Entity player) {
    if (player_ && player == player_) finish();
}
