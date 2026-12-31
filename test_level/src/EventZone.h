#pragma once
#include <nos/actor.hpp>

#include "Item.h"

/// Does what it's set to when the player walks into its collision volume: tells
/// objects an event each (slam a door, wake a monster, turn a lamp off, play a
/// sound, hide a thing), shows a line on the screen, moves a thing to a place,
/// adds a prefab (a thing that falls, a figure at the end of the hall), plays a
/// particle system (sparks from a lamp that dies) or throws
/// a thing that simulates physics at the player (a crate falling off its stack),
/// and sets a flag of the game or adds to a count (engine: `game`).
/// Attach it to an Empty and give that a volume in Properties (Collision Volume:
/// a Box, Collision Filter: Overlap Characters).
///
/// Its conditions: only with an item in the Inventory, only once a flag is set
/// (by another zone, a Pickup taken...), not once another is, only once a count
/// is high enough, only while a thing isn't looked at, and only while it's
/// enabled (the events enable and disable: Unreal's Gate). They're asked as the
/// player walks in and as long as they stay inside; once they're met it's done
/// (for `once`), and after `delay` it fires, as soon as `unless_seen` isn't seen.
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
    /// A particle system played then: sparks from a lamp that dies, a puff of dust.
    /// It goes by itself once it's done.
    std::string particle_system;
    /// Where it plays, turned as it is (the lamp, an Empty placed for it); none plays
    /// it in the middle of the zone.
    nos::Entity particle_system_at;
    /// A number of the particle system (a user parameter, e.g. "Amount") set as it
    /// plays: one system for a lamp that only flickers out and one that bursts.
    std::string particle_number;
    /// What particle_number is set to.
    float particle_number_value = 1.0f;
    /// A thing that simulates physics, thrown toward the player then (level
    /// with the ground, a little up).
    nos::Entity push;
    /// How fast it's thrown, whatever it weighs.
    float push_speed = 2.0f;
    /// How long to wait first.
    float delay = 0.0f;
    /// Only the first time the player walks in.
    bool once = true;
    /// Fires at all; off, it waits for the event enable (a Gate that starts closed).
    bool enabled = true;
    /// Only while this is kept in the player's Inventory.
    nos::DataRef<Item> needs_item;
    /// Only once this flag of the game is set, e.g. "tape taken".
    std::string needs_flag;
    /// Not once this flag is set: its own set_flag, to fire once in all, saves too.
    std::string unless_flag;
    /// Only once this count of the game is high enough.
    std::string needs_count;
    /// How high needs_count has to be.
    int needs_count_at_least = 1;
    /// Only while the player doesn't see this: not drawn in a view, or something
    /// between their eyes and it.
    nos::Entity unless_seen;
    /// A flag of the game set as it fires.
    std::string set_flag;
    /// A count of the game added to as it fires.
    std::string add_to_count;
    /// What's added to it.
    int add_to_count_by = 1;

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
        f.add("particle_system", &EventZone::particle_system).asset(nos::AssetKind::ParticleSystem);
        f.add("particle_system_at", &EventZone::particle_system_at);
        f.add("particle_number", &EventZone::particle_number);
        f.add("particle_number_value", &EventZone::particle_number_value);
        f.add("push", &EventZone::push);
        f.add("push_speed", &EventZone::push_speed).units(nos::Unit::MetresPerSecond).clamp_min(0);
        f.add("delay", &EventZone::delay).units(nos::Unit::Seconds).clamp_min(0);
        f.add("once", &EventZone::once);
        f.add("enabled", &EventZone::enabled);
        f.add("needs_item", &EventZone::needs_item);
        f.add("needs_flag", &EventZone::needs_flag);
        f.add("unless_flag", &EventZone::unless_flag);
        f.add("needs_count", &EventZone::needs_count);
        f.add("needs_count_at_least", &EventZone::needs_count_at_least);
        f.add("unless_seen", &EventZone::unless_seen);
        f.add("set_flag", &EventZone::set_flag);
        f.add("add_to_count", &EventZone::add_to_count);
        f.add("add_to_count_by", &EventZone::add_to_count_by);
    }

    static void answers(nos::EventList& e) {
        e.add("enable", "Lets it fire again once its conditions are met (a Gate's Open)");
        e.add("disable", "It doesn't fire until it's enabled again (a Gate's Close)");
    }

    void on_overlap_begin(nos::Entity other) override;
    void on_overlap_end(nos::Entity other) override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_end() override;

private:
    /// Waits while the player is inside until its conditions are met, then fires
    /// after its delay; one wait at a time.
    void wait_to_fire();
    /// Whether everything it's set to wait for is so now.
    bool conditions_met();
    /// The player sees `what`: drawn in a view lately and nothing between the
    /// player's view and it.
    bool is_seen(nos::Entity what);
    /// Does all it's set to, `delay` seconds after the player walked in.
    void fire();
    /// Shows `text` at the bottom of the screen for `text_seconds`.
    void show_text();
    /// Moves `move` to `move_to` over `move_seconds`.
    void start_move();
    /// Throws `push` toward the player at `push_speed`.
    void throw_at_player();

    bool done = false;
    /// The player is in its volume.
    bool inside = false;
    /// A wait_to_fire is under way.
    bool waiting = false;
    /// The screen root of the line, while it's shown (removed with it).
    nos::Entity text_screen;
};
