#pragma once
#include <nos/actor.hpp>

#include <string>
#include <vector>

/// A cutscene: plays a sequence (a file made on the Timeline) as play starts, or
/// when sent "play", with the player's controls off until it ends, and lets the
/// player skip it. Put it on an object of the level (an Empty with this class).
///
/// - It plays through `sequence_player`, a placed Sequence Player (its Play on Start
///   off), sending it "play" and "skip"; that player's When Finished tells this object
///   "finished", which gives the controls back. With none, it plays `sequence` itself
///   (sequences.play) and hears it end (on_sequence_finished).
/// - While it plays, the mapping contexts in `contexts_off` are off (the player's
///   walking and looking, the hands, the flashlight), and back on as it ends; those
///   that weren't on stay off.
/// - With `hide_player`, the player's body is hidden while it plays (its own view is
///   a camera's then), and shown again as it ends.
/// - The action "Skip" skips to its end (sequences.skip_to_end: everything as at its
///   end, the view the player's own at once). Its key is `skip_key`, bound in a
///   mapping context of its own, "Cutscene", on only while it plays and above the
///   others, so the key does nothing else then; empty binds none (the project's own
///   binding of "Skip" is used). "[Space] Skip" shows in a corner, with the key bound now.
/// - "skip" sent to it skips it too; "play" plays it again.
/// - With a `seen_flag`, it plays as play starts only until it has been seen.
///
/// Written from general engine functions (events.send to a Sequence Player,
/// sequences.play / skip_to_end, on_sequence_finished, input.bind_key / add_context / remove_context /
/// has_context / action_started / keys_for_action, rendering.set_visible, widgets):
/// the engine takes no controls away and reads no skip key itself.
class Cutscene : public nos::Actor {
public:
    /// To hide its hint while a screen has the game paused (the sequence waits too).
    static constexpr bool ticks_when_paused = true;

    /// The placed Sequence Player that plays it; its When Finished tells this object
    /// "finished". Unreal: a Level Sequence Actor's player, played from code.
    nos::Entity sequence_player;
    /// The sequence it plays itself when it has no sequence_player.
    std::string sequence;
    /// Plays it as play starts.
    bool play_on_start = true;
    /// A flag of the game (engine: `game`) set as it plays; with it set, it doesn't play
    /// as play starts: an intro seen once, then not again in a game continued from a
    /// save. Empty for none.
    std::string seen_flag;
    /// The mapping contexts turned off while it plays.
    std::vector<std::string> contexts_off = {"Player", "Hands", "Flashlight"};
    /// Hides the player's body while it plays. Unreal: a Level Sequence's Hide Player.
    bool hide_player = true;
    /// The key that skips it (for the action "Skip"); empty: the project's.
    std::string skip_key = "Space";
    /// The hint's height, in pixels of a 480-line picture; 0 shows none.
    float hint_size = 14.0f;

    static void fields(nos::Fields<Cutscene>& f) {
        f.add("sequence_player", &Cutscene::sequence_player);
        f.add("sequence", &Cutscene::sequence).asset(nos::AssetKind::Sequence);
        f.add("play_on_start", &Cutscene::play_on_start);
        f.add("seen_flag", &Cutscene::seen_flag);
        f.add("contexts_off", &Cutscene::contexts_off);
        f.add("hide_player", &Cutscene::hide_player);
        f.add("skip_key", &Cutscene::skip_key);
        f.add("hint_size", &Cutscene::hint_size).units(nos::Unit::Pixels).clamp_min(0);
    }

    /// What its on_event answers.
    static void answers(nos::EventList& e) {
        e.add("play", "Plays its sequence from the start, the player's controls off");
        e.add("skip", "Skips to the end of its sequence, if it plays");
        e.add("finished", "Its Sequence Player's sequence ended: the controls back (its When Finished)");
    }

    void on_begin() override;
    void on_tick(float dt) override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_sequence_finished(nos::Entity player) override;

private:
    /// Starts the sequence, takes the controls and shows the hint.
    void play();
    /// Gives the controls back and takes the hint off.
    void finish();
    /// Skips to the end of what it plays.
    void skip();
    /// It plays now (through sequence_player or itself).
    bool playing_ = false;
    /// What sequences.play gave, when it plays the sequence itself; none otherwise.
    nos::Entity player_;
    /// The contexts it turned off, to turn on again.
    std::vector<std::string> turned_off_;
    /// The player's body it hid, to show again.
    nos::Entity hidden_;
    /// The "[Space] Skip" hint's widget.
    nos::Entity hint_root_;
};
