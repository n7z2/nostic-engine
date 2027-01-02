// A class only for tests/classes.rs, not one of the Apartment's: it tries the
// collision filter functions from C++ and tags itself with what they did. Ahead
// of it (-Z) stand "Bars" (a Custom filter that ignores Sight, as the
// Apartment's window bar) and a "Wall" behind them.
// - When it begins: "BarsCustom" if Bars' filter is Custom, "SightIgnored" if
//   Bars ignore Sight, "SolidWall" if the Wall is Solid; "SelfCustom" after it
//   sets its own response to Character to Overlap; "KeptOnUnknown" if a filter
//   there's none of left it Custom; "Overlaps" after it turns its overlap events
//   on (it's Static: off by default), "Quiet" after it turns its hit events off;
//   "WallNoCollision" after it gives the Wall No Collision... first it waits.
// - After 0.2 s (the level can be collided with): "SawWall" if a Sight ray goes
//   through Bars to the Wall, "SawBrick" if it says the Wall is made of
//   Physics/Brick.physmat.ron, of the surface Brick; "CameraStopped" if a Camera
//   ray stops at Bars, "BarsDefault" if Bars are made of none (Default); then the
//   Wall gets No Collision ("WallNoCollision").
// - After 0.4 s: "WallGone" if a Sight ray now passes the Wall too.
#include <nos/actor.hpp>

class CollisionProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;

    void on_begin() override {
        nos::Entity bars = world.find("Bars");
        nos::Entity wall = world.find("Wall");
        if (physics.collision_filter_of(bars) == "Custom") tags.add(self, "BarsCustom");
        if (physics.collision_response_of(bars, "Sight") == nos::CollisionResponse::Ignore) tags.add(self, "SightIgnored");
        if (physics.collision_filter_of(wall) == "Solid") tags.add(self, "SolidWall");

        physics.set_collision_response(self, "Character", nos::CollisionResponse::Overlap);
        if (physics.collision_filter_of(self) == "Custom" &&
            physics.collision_response_of(self, "Character") == nos::CollisionResponse::Overlap)
            tags.add(self, "SelfCustom");
        physics.set_collision_filter(self, "Ghosts");
        if (physics.collision_filter_of(self) == "Custom") tags.add(self, "KeptOnUnknown");

        bool before = physics.overlap_events_of(self);
        physics.set_overlap_events(self, true);
        if (!before && physics.overlap_events_of(self)) tags.add(self, "Overlaps");
        physics.set_hit_events(self, false);
        if (!physics.hit_events_of(self)) tags.add(self, "Quiet");

        timers.after(0.2f, [this, bars, wall] {
            nos::Vec3 from = transform.location();
            nos::Vec3 to = from + nos::Vec3(0.0f, 0.0f, -20.0f);
            auto seen = physics.cast_ray(from, to);
            if (seen && seen->object == wall) tags.add(self, "SawWall");
            if (seen && seen->surface == "Brick" && seen->physics_material == "Physics/Brick.physmat.ron")
                tags.add(self, "SawBrick");
            auto camera = physics.cast_ray_of_kind(from, to, "Camera");
            if (camera && camera->object == bars) tags.add(self, "CameraStopped");
            if (camera && camera->surface == "Default" && camera->physics_material.empty()) tags.add(self, "BarsDefault");
            physics.set_collision_filter(wall, "No Collision");
            if (physics.collision_filter_of(wall) == "No Collision") tags.add(self, "WallNoCollision");
        });
        timers.after(0.4f, [this] {
            nos::Vec3 from = transform.location();
            if (!physics.cast_ray(from, from + nos::Vec3(0.0f, 0.0f, -20.0f))) tags.add(self, "WallGone");
        });
    }
};

extern "C" const NosClass* const* collision_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(CollisionProbe)};
    *count = 1;
    return list;
}
