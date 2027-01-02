// A class only for tests/classes.rs, not one of the Apartment's: a character's
// floor from C++ (movement.floor, floor_of). It stands on "Rug" (of
// Physics/Carpet.physmat.ron, the surface Carpet); "Other", the player beside
// it, stands on "Floor" (made of none). Each frame it tags itself with what it
// finds:
// - "OnCarpet" if its floor is the Rug, facing up, no distance, of the carpet;
// - "OtherOnDefault" if Other's floor is the Floor, of no physics material, of
//   the surface Default; "RugNoCharacter" if the Rug (not a character) has none;
// - after 0.3 s it jumps: "InAir" if it then has no floor, "BackOnCarpet" if it
//   lands on the Rug again.
#include <nos/actor.hpp>

class FloorProbe : public nos::Character {
public:
    void on_tick(float dt) override {
        waited += dt;
        nos::Entity rug = world.find("Rug");
        auto floor = movement.floor();
        bool on_carpet = floor && floor->object == rug && floor->normal.y > 0.99f && floor->distance == 0.0f &&
                         floor->surface == "Carpet" && floor->physics_material == "Physics/Carpet.physmat.ron";
        if (on_carpet) tags.add(self, jumped ? "BackOnCarpet" : "OnCarpet");
        auto other = movement.floor_of(world.find("Other"));
        if (other && other->object == world.find("Floor") && other->physics_material.empty() && other->surface == "Default")
            tags.add(self, "OtherOnDefault");
        if (!movement.floor_of(rug)) tags.add(self, "RugNoCharacter");
        if (jumped && !floor) tags.add(self, "InAir");
        if (!jumped && waited > 0.3f && on_carpet) {
            jumped = true;
            movement.jump();
        }
    }

private:
    bool jumped = false;
    float waited = 0.0f;
};

extern "C" const NosClass* const* floor_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(FloorProbe)};
    *count = 1;
    return list;
}
