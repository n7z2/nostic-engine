// Classes only for tests/classes.rs, not the Apartment's: the level's rules
// from C++.
// WorldProbe, in its on_begin, reads and sets gravity and the time scale and
// tags itself:
// - "EarthGravity" if gravity is -9.81 before it's set; "GravitySet" if -3 reads
//   back as -3; "NanGravityLeftOut" if setting NaN leaves it so;
// - "ScaleSet" if 2 reads back as 2; "NanScaleLeftOut" if setting NaN leaves it
//   so; "ZeroKeptAbove" if 0 reads back as 0.0001;
// then leaves gravity at -20 and the time scale at 0.5. After its first tick,
// over the next 60 ticks (a second), "SlowSeconds" if on_tick got half a second.
// Faller says nothing about falling out of the level: the engine's own
// (actor.hpp's) removes it.
// GameProbe, made for Level Settings > Game's rules or HUD class, tags itself in
// its on_begin "IsRules" if world.game_rules() is itself, "IsHud" if world.hud()
// is, "BothFound" if each finds an object, and "PlayerFound" if there's a
// player pawn.
#include <nos/actor.hpp>

#include <cmath>
#include <limits>

class WorldProbe : public nos::Actor {
public:
    void on_begin() override {
        const float nan = std::numeric_limits<float>::quiet_NaN();
        if (std::fabs(world.gravity() + 9.81f) < 1e-4f) tags.add(self, "EarthGravity");
        world.set_gravity(-3.0f);
        if (world.gravity() == -3.0f) tags.add(self, "GravitySet");
        world.set_gravity(nan);
        if (world.gravity() == -3.0f) tags.add(self, "NanGravityLeftOut");
        world.set_time_scale(2.0f);
        if (world.time_scale() == 2.0f) tags.add(self, "ScaleSet");
        world.set_time_scale(nan);
        if (world.time_scale() == 2.0f) tags.add(self, "NanScaleLeftOut");
        world.set_time_scale(0.0f);
        if (world.time_scale() == 0.0001f) tags.add(self, "ZeroKeptAbove");
        world.set_gravity(-20.0f);
        world.set_time_scale(0.5f);
    }

    void on_tick(float dt) override {
        count += 1;
        // The first tick's seconds were of the frame before the scale changed.
        if (count == 1) return;
        seconds += dt;
        if (count == 61 && std::fabs(seconds - 0.5f) < 0.03f) tags.add(self, "SlowSeconds");
    }

private:
    int count = 0;
    float seconds = 0.0f;
};

class Faller : public nos::Actor {
public:
    static constexpr bool ticks = false;
};

class GameProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;

    void on_begin() override {
        if (world.game_rules() == self) tags.add(self, "IsRules");
        if (world.hud() == self) tags.add(self, "IsHud");
        if (world.game_rules() && world.hud()) tags.add(self, "BothFound");
        if (world.player_pawn()) tags.add(self, "PlayerFound");
    }
};

extern "C" const NosClass* const* world_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(WorldProbe), NOS_CLASS(Faller), NOS_CLASS(GameProbe)};
    *count = 3;
    return list;
}
