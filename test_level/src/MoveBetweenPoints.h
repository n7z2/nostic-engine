#pragma once
#include <nos/actor.hpp>

#include <vector>

/// Moves its component, and what's on it, from where it's placed through points of
/// the level, at a steady speed, waiting at each: a patrolling light, a lift, a
/// moving platform, a thing carried round a room. The points are objects placed for
/// it (Empties); it goes to where each is and keeps its own turn. After the last it
/// goes straight back to where it started and round again, or with ping_pong back
/// the way it came; with loop off it stops at the last point, or with ping_pong back
/// where it started. It moves by how far it went each frame, so another class (a
/// FloatUpDown) can move the same thing too. Starts moving as play starts, or on the
/// event "start" (start_moving off); "stop" stops it where it is until "start". A
/// component's class (Properties > Components > + Add > MoveBetweenPoints), for a
/// component on its object itself, of an object not attached to another; put it on
/// a Movable object, as a Static one's baked light stays where it was baked. Unreal: UInterpToMovementComponent (its control
/// points, Loop Reset or Ping Pong, One Shot).
class MoveBetweenPoints : public nos::Component {
public:
    /// Where it goes, in this order: objects placed for it.
    std::vector<nos::Entity> points;
    /// How fast it goes.
    float speed = 1.0f;
    /// How long it waits at each point, and back where it started.
    float wait = 0.0f;
    /// Comes back through the points the way it came, instead of from the last
    /// straight to where it started.
    bool ping_pong = false;
    /// Goes on for ever; off, it stops at the last point (with ping_pong, back where
    /// it started).
    bool loop = true;
    /// Moves as play starts; off, it waits for the event "start".
    bool start_moving = true;
    /// Moves its whole object instead of only this component (Unreal's movement
    /// components move their actor's root).
    bool moves_object = false;

    static void fields(nos::Fields<MoveBetweenPoints>& f) {
        f.add("points", &MoveBetweenPoints::points);
        f.add("speed", &MoveBetweenPoints::speed).units(nos::Unit::MetresPerSecond).clamp_min(0.01);
        f.add("wait", &MoveBetweenPoints::wait).units(nos::Unit::Seconds).clamp_min(0);
        f.add("ping_pong", &MoveBetweenPoints::ping_pong);
        f.add("loop", &MoveBetweenPoints::loop);
        f.add("start_moving", &MoveBetweenPoints::start_moving);
        f.add("moves_object", &MoveBetweenPoints::moves_object);
    }

    /// What its on_event answers (events.answered_by), each with what it does.
    static void answers(nos::EventList& e) {
        e.add("start", "Starts moving, or goes on from where it stopped");
        e.add("stop", "Stops where it is");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_tick(float dt) override;

    /// Moving: started, not stopped, not done.
    bool is_moving() const { return moving && !done; }

private:
    /// Goes on to the stop after the one it got to; false if that was the end.
    bool next_stop();

    nos::Entity moved;
    /// Where it stops, from what it moves is on: where it started first, then its
    /// points.
    std::vector<nos::Vec3> stops;
    /// Where it is on its way.
    nos::Vec3 here;
    size_t going_to = 0;
    /// Going back through the points (ping_pong).
    bool back = false;
    bool moving = false;
    bool done = false;
    float waiting = 0.0f;
};
