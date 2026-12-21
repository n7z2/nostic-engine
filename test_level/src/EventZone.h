#pragma once
#include <nos/actor.hpp>

/// Does what it's set to when the player walks into its collision volume: tells
/// objects an event each (slam a door, wake a monster, turn a lamp off, play a
/// sound, hide a thing), shows a line on the screen, moves a thing to a place,
/// adds a prefab (a thing that falls, a figure at the end of the hall) or throws
/// a thing that simulates physics at the player (a crate falling off its stack).
/// Attach it to an Empty and give that a volume in Properties (Collision Volume:
/// a Box, Triggered By: Only Characters).
class EventZone : public nos::Actor {
public:
    static constexpr bool ticks = false;

    /// The objects to tell, each its own event: a Door's close, a lamp's
    /// turn_off, a sound's play, any object's hide. Told in this order.
    std::vector<nos::EventCall> tell;
    /// And every object with this tag, e.g. "Door" (set in their Details).
    std::string tag;
    /// What to tell the tagged objects, e.g. "close" for a Door.
    std::string tag_event = "open";
    /// A line shown at the bottom of the screen then.
    std::string text;
    /// How long the line stays.
    float text_seconds = 3.0f;
    /// A thing moved then, one that doesn't simulate physics: a chair that
    /// slides, a door of a cupboard that swings.
    nos::Entity move;
    /// Where it goes, turned as it is (an Empty placed for it).
    nos::Entity move_to;
    /// How long it takes to get there, starting and stopping softly; 0 at once.
    float move_seconds = 1.0f;
    /// A prefab to add then, e.g. something that falls from a shelf.
    std::string prefab;
    /// Where the prefab goes, turned as it is (an Empty placed for it); none
    /// puts it on the floor under the zone, turned as the zone is.
    nos::Entity prefab_at;
    /// A thing that simulates physics, thrown toward the player then (level
    /// with the ground, a little up).
    nos::Entity push;
    /// How fast it's thrown, whatever it weighs.
    float push_speed = 2.0f;
    /// How long to wait first.
    float delay = 0.0f;
    /// Only the first time the player walks in.
    bool once = true;

    static void fields(nos::Fields<EventZone>& f) {
        f.add("tell", &EventZone::tell);
        f.add("tag", &EventZone::tag);
        f.add("tag_event", &EventZone::tag_event);
        f.add("text", &EventZone::text);
        f.add("text_seconds", &EventZone::text_seconds).units(nos::Unit::Seconds).clamp_min(0);
        f.add("move", &EventZone::move);
        f.add("move_to", &EventZone::move_to);
        f.add("move_seconds", &EventZone::move_seconds).units(nos::Unit::Seconds).clamp_min(0);
        f.add("prefab", &EventZone::prefab).asset(nos::AssetKind::Prefab);
        f.add("prefab_at", &EventZone::prefab_at);
        f.add("push", &EventZone::push);
        f.add("push_speed", &EventZone::push_speed).units(nos::Unit::MetresPerSecond).clamp_min(0);
        f.add("delay", &EventZone::delay).units(nos::Unit::Seconds).clamp_min(0);
        f.add("once", &EventZone::once);
    }

    void on_overlap_begin(nos::Entity other) override;
    void on_end() override;

private:
    /// Does all it's set to, `delay` seconds after the player walked in.
    void fire();
    /// Shows `text` at the bottom of the screen for `text_seconds`.
    void show_text();
    /// Moves `move` to `move_to` over `move_seconds`.
    void start_move();
    /// Throws `push` toward the player at `push_speed`.
    void throw_at_player();

    bool done = false;
    /// The screen root of the line, while it's shown (removed with it).
    nos::Entity text_screen;
};
