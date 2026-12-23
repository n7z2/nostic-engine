#pragma once
#include <nos/actor.hpp>

/// Turns and slides its component, and what's on it, to an open place and back, over
/// a time, starting and stopping softly: a cupboard door, a drawer, a hatch, a
/// sliding panel. It turns round its own up where it's placed, so for a door put
/// this component at the hinge and the door's model on it. Opens and shuts on the
/// events "open", "close" and "toggle", sent to this component (events.send, with
/// components.find to find it); another class reads is_open with
/// components.get<OpenClose>. A component's class (Properties > Components > + Add >
/// OpenClose); put it on a Movable object, as a Static one's baked light stays where
/// it was baked. Unreal: a Timeline in a door's Blueprint, driving its relative
/// rotation and location.
class OpenClose : public nos::Component {
public:
    /// Degrees it turns round its own up (its Y) to open; less than 0 the other way.
    float angle = 90.0f;
    /// Metres it slides to open to its own right (its X), as placed.
    float slide_x = 0.0f;
    /// Metres it slides to open up (its Y), as placed.
    float slide_y = 0.0f;
    /// Metres it slides to open back (its Z; -Z is its front), as placed.
    float slide_z = 0.0f;
    /// How long opening or shutting takes.
    float seconds = 1.0f;
    /// Open as play starts.
    bool start_open = false;
    /// Moves its whole object instead of only this component (Unreal's movement
    /// components move their actor's root).
    bool moves_object = false;
    /// Played from it as it starts to open: a sound file or folder.
    std::string open_sound;
    /// Played from it as it starts to shut: a sound file or folder.
    std::string close_sound;

    static void fields(nos::Fields<OpenClose>& f) {
        f.add("angle", &OpenClose::angle).units(nos::Unit::Degrees).clamp_min(-360).clamp_max(360);
        f.add("slide_x", &OpenClose::slide_x).units(nos::Unit::Metres);
        f.add("slide_y", &OpenClose::slide_y).units(nos::Unit::Metres);
        f.add("slide_z", &OpenClose::slide_z).units(nos::Unit::Metres);
        f.add("seconds", &OpenClose::seconds).units(nos::Unit::Seconds).clamp_min(0);
        f.add("start_open", &OpenClose::start_open);
        f.add("moves_object", &OpenClose::moves_object);
        f.add("open_sound", &OpenClose::open_sound).asset(nos::AssetKind::Sound);
        f.add("close_sound", &OpenClose::close_sound).asset(nos::AssetKind::Sound);
    }

    /// What its on_event answers (events.answered_by), each with what it does.
    static void answers(nos::EventList& e) {
        e.add("open", "Opens");
        e.add("close", "Shuts");
        e.add("toggle", "Opens if it's shut or shutting, else shuts");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_tick(float dt) override;

    /// Open or opening.
    bool is_open() const { return open; }

private:
    /// Opens (true) or shuts, with its sound if it wasn't already going that way.
    void go(bool to_open);
    /// Where it is `amount` of the way open (0 shut, 1 open), eased.
    nos::Transform at(float amount) const;

    nos::Entity moved;
    nos::Transform shut;
    bool open = false;
    /// How far open it is, 0 to 1.
    float share = 0.0f;
};
