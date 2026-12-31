// A class only for tests/classes.rs, not one of the Apartment's: the particles
// group from C++. As it begins it:
// - plays `system` (a field, as chosen in Properties) at (1, 2, 3) turned a
//   quarter to the left, tagging itself "Spawned" if it's given one that's on;
// - plays it attached to itself 0.5 m up, tagging "Attached";
// - tags "Refused" if a file that isn't there plays nothing, and one attached to
//   no object either;
// - turns `target` (a Particles object) off, tagging "Off" if it's off then, and
//   on again from its start, tagging "On" if it's on; "NotParticles" if itself,
//   not particles, is never on;
// - plays `system` at (1, 2, 3) without Auto Activate, tagging "Waiting" if it's
//   off then, sets its number "Amount" to 0.5 (and a colour it hasn't, which does
//   nothing) and activates it; and attached to itself without Auto Destroy,
//   tagging "Kept" if it's on.
#include <nos/actor.hpp>

class ParticleProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;
    std::string system;
    nos::Entity target;

    static void fields(nos::Fields<ParticleProbe>& f) {
        f.add("system", &ParticleProbe::system).asset(nos::AssetKind::ParticleSystem);
        f.add("target", &ParticleProbe::target);
    }

    void on_begin() override {
        nos::Transform at;
        at.translation = nos::Vec3(1.0f, 2.0f, 3.0f);
        at.rotation = nos::Quat::from_rotation_y(1.5707964f);
        nos::Entity played = particles.spawn_at(system, at);
        if (played && particles.is_active(played)) tags.add(self, "Spawned");
        nos::Transform up;
        up.translation = nos::Vec3(0.0f, 0.5f, 0.0f);
        if (particles.spawn_attached(system, self, "", up)) tags.add(self, "Attached");
        if (!particles.spawn_at("Particles/Not There.particles.ron", at) && !particles.spawn_attached(system, nos::Entity())) {
            tags.add(self, "Refused");
        }
        particles.deactivate(target);
        if (!particles.is_active(target)) tags.add(self, "Off");
        particles.activate(target, true);
        if (particles.is_active(target)) tags.add(self, "On");
        particles.activate(self);
        if (!particles.is_active(self)) tags.add(self, "NotParticles");
        nos::ParticleSpawnOptions waits;
        waits.auto_activate = false;
        nos::Entity waiting = particles.spawn_at_with(system, at, waits);
        if (waiting && !particles.is_active(waiting)) tags.add(self, "Waiting");
        particles.set_number(waiting, "Amount", 0.5f);
        particles.set_colour(waiting, "No Such Colour", nos::Colour(1.0f, 0.0f, 0.0f));
        particles.activate(waiting);
        nos::ParticleSpawnOptions keeps;
        keeps.auto_destroy = false;
        nos::Entity kept = particles.spawn_attached_with(system, self, "", up, keeps);
        if (kept && particles.is_active(kept)) tags.add(self, "Kept");
    }
};

extern "C" const NosClass* const* particle_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(ParticleProbe)};
    *count = 1;
    return list;
}
