#pragma once
#include <nos/actor.hpp>

/// Bobs its component, and what's on it, up and down where it's placed, smoothly
/// and for ever: a thing in water, a ghostly hovering object, a lift that sways. Up
/// is its object's up (the world's, with moves_object). It starts where it's placed,
/// going up, so the level looks as placed when play starts. It moves by how far it
/// went each frame, so another class (a Spin, a MoveBetweenPoints) can move the same
/// thing too: a hovering thing that turns. A component's class (Properties >
/// Components > + Add > FloatUpDown); put it on a Movable object, as a Static one's
/// baked light stays where it was baked. Unreal has no such component: a
/// Timeline or a sine in Tick moving a scene component does it.
class FloatUpDown : public nos::Component {
public:
    /// How far above and below where it's placed it goes.
    float height = 0.1f;
    /// How long one bob up and down takes.
    float seconds = 3.0f;
    /// Moves its whole object instead of only this component (Unreal's movement
    /// components move their actor's root).
    bool moves_object = false;

    static void fields(nos::Fields<FloatUpDown>& f) {
        f.add("height", &FloatUpDown::height).units(nos::Unit::Metres).clamp_min(0);
        f.add("seconds", &FloatUpDown::seconds).units(nos::Unit::Seconds).clamp_min(0.1);
        f.add("moves_object", &FloatUpDown::moves_object);
    }

    void on_begin() override;
    void on_tick(float dt) override;

private:
    nos::Entity moved;
    float time = 0.0f;
    /// How far up it is from where it's placed.
    float up = 0.0f;
};
