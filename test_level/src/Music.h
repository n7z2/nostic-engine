#pragma once
#include <nos/actor.hpp>

#include <array>

/// The Apartment's music: one piece in three layers, calm, tense and chase, all
/// started together as play starts and looping in step, the ones not wanted at
/// volume 0 (sound.set_volume), so the one brought up comes in where the others
/// are. Which is heard goes by tags, so it needs to know no one in particular:
/// while an object is tagged `tense_tag` (the Stalker, awake) it's tense, while one
/// is tagged `chase_tag` (the Stalker going for the player) it's chase, kept
/// `chase_hold` seconds after. A change waits for the layers' next beat
/// (sound.time), then crossfades. When an object is tagged `tense_tag` after
/// none was, the `stinger` plays, and the layers duck to `stinger_ducks_to` until it
/// has played (sound.is_playing). Place one in a level, anywhere: it's heard
/// everywhere.
class Music : public nos::Actor {
public:
    /// Heard while nothing is tagged `tense_tag` or `chase_tag`: a loop (sound file).
    std::string calm_layer;
    /// Heard while something is tagged `tense_tag`: a loop as long as the calm one.
    std::string tense_layer;
    /// Heard while something is tagged `chase_tag`: a loop as long as the calm one.
    std::string chase_layer;
    /// Played once when something is tagged `tense_tag` after nothing was.
    std::string stinger;
    /// The sound group the layers play in (Project Settings > Sound).
    std::string group = "Music";
    /// The sound group the stinger plays in.
    std::string stinger_group = "Music";
    /// How loud the layer heard is.
    float volume = 0.8f;
    /// How loud the stinger is.
    float stinger_volume = 1.0f;
    /// Seconds a change to calm or tense takes, the old layer going as the new comes.
    float crossfade = 2.0f;
    /// Seconds a change to chase takes.
    float chase_crossfade = 0.4f;
    /// Seconds between the layers' beats, which a change waits for; 0 changes at once.
    float beat = 1.0f;
    /// What an object is tagged while the music is tense; empty: never.
    std::string tense_tag = "Awake";
    /// What an object is tagged while the music is chase; empty: never.
    std::string chase_tag = "Chasing";
    /// Seconds the chase goes on after nothing is tagged `chase_tag`.
    float chase_hold = 4.0f;
    /// The layers' volume while the stinger plays, of what it was (1: not ducked).
    /// With a stinger group that ducks the music in Project Settings > Sound, 1.
    float stinger_ducks_to = 0.3f;
    /// Seconds the layers take to come back after the stinger.
    float duck_fade_out = 1.5f;

    static void fields(nos::Fields<Music>& f) {
        f.add("calm_layer", &Music::calm_layer).asset(nos::AssetKind::Sound);
        f.add("tense_layer", &Music::tense_layer).asset(nos::AssetKind::Sound);
        f.add("chase_layer", &Music::chase_layer).asset(nos::AssetKind::Sound);
        f.add("stinger", &Music::stinger).asset(nos::AssetKind::Sound);
        f.add("group", &Music::group);
        f.add("stinger_group", &Music::stinger_group);
        f.add("volume", &Music::volume).clamp_min(0);
        f.add("stinger_volume", &Music::stinger_volume).clamp_min(0);
        f.add("crossfade", &Music::crossfade).units(nos::Unit::Seconds).clamp_min(0);
        f.add("chase_crossfade", &Music::chase_crossfade).units(nos::Unit::Seconds).clamp_min(0);
        f.add("beat", &Music::beat).units(nos::Unit::Seconds).clamp_min(0);
        f.add("tense_tag", &Music::tense_tag);
        f.add("chase_tag", &Music::chase_tag);
        f.add("chase_hold", &Music::chase_hold).units(nos::Unit::Seconds).clamp_min(0);
        f.add("stinger_ducks_to", &Music::stinger_ducks_to).clamp_min(0).clamp_max(1);
        f.add("duck_fade_out", &Music::duck_fade_out).units(nos::Unit::Seconds).clamp_min(0);
    }

    void on_begin() override;
    void on_tick(float dt) override;

private:
    enum Layer { Calm, Tense, Chase };
    /// Something has the tag (an empty one nothing has).
    bool tagged(const std::string& tag);
    /// The layer the tags ask for now.
    Layer wanted(float dt);
    /// Whether the layers crossed a beat since the last time this was asked.
    bool on_beat();
    /// Has each layer go to its volume, over `seconds`, if it isn't on its way there.
    void send_volumes(float seconds);

    std::array<nos::Entity, 3> layers{};
    /// The volume each layer was last sent to.
    std::array<float, 3> sent{-1.0f, -1.0f, -1.0f};
    Layer heard = Calm;
    bool was_tense = false;
    /// It has looked at the tags once: what's tagged as play starts plays no stinger.
    bool started = false;
    float since_chased = 1e9f;
    long last_beat = -1;
    nos::Entity stinger_voice;
    bool ducked = false;
};
