// A class only for tests/classes.rs, not one of the Apartment's: attaching to a
// point of a model, showing and hiding, physics on and off, from C++. Its fields
// name a robot whose model has a point "Hand", a ball that simulates physics and a
// lamp standing on the robot. It tags itself with what went right:
// - as it begins: "Points" if the robot's points are Arm, Hand and one with a name
//   of 80 letters, then Hook, added to the model in its import settings, "HandAt" if
//   Hand is 1.5 m above the robot, "HookAt" if Hook is 0.2 m above Hand and this object
//   goes there when it's attached to it, "NoFoot" if there's no point Foot to ask for or
//   attach to; attaches the ball to Hand, 0.5 m ahead,
//   keeping its size, and the lamp to the robot where it stands; "Attached" if both
//   say so and the ball isn't simulated any more;
// - at 0.2 s: hides the robot but not what's attached; "HiddenAlone"; hides the ball;
// - at 0.4 s: shows the robot with what's attached; "ShownAll"; lets go of the ball;
//   "SimulatedAgain";
// - at 0.6 s: turns its physics off and the lamp's on; "Switched" if so.
#include <nos/actor.hpp>

class Carrier : public nos::Actor {
public:
    nos::Entity robot;
    nos::Entity ball;
    nos::Entity lamp;

    static void fields(nos::Fields<Carrier>& f) {
        f.add("robot", &Carrier::robot);
        f.add("ball", &Carrier::ball);
        f.add("lamp", &Carrier::lamp);
    }

    void on_begin() override {
        tag_if(transform.attach_points(robot) == std::vector<std::string>{"Arm", "Hand", std::string(80, 'x'), "Hook"}, "Points");
        std::optional<nos::Transform> hand = transform.attach_point(robot, "Hand");
        std::optional<nos::Vec3> at = transform.location_of(robot);
        tag_if(hand && at && (hand->translation - *at - nos::Vec3(0.0f, 1.5f, 0.0f)).length() < 0.001f, "HandAt");
        std::optional<nos::Transform> hook = transform.attach_point(robot, "Hook");
        bool hooked = hand && hook && transform.attach_to(self, robot, "Hook");
        hooked = hooked && (hook->translation - hand->translation - nos::Vec3(0.0f, 0.2f, 0.0f)).length() < 0.001f;
        transform.detach(self); // it stays where that was
        tag_if(hooked && (transform.location_of(self).value_or(nos::Vec3()) - hook->translation).length() < 0.001f, "HookAt");
        tag_if(!transform.attach_point(robot, "Foot") && !transform.attach_to(ball, robot, "Foot"), "NoFoot");
        nos::Transform ahead;
        ahead.translation = nos::Vec3(0.0f, 0.0f, -0.5f);
        bool both = transform.attach_to(ball, robot, "Hand", ahead);
        both = transform.attach_to(lamp, robot, "", {}, nos::AttachRules::keep_place()) && both;
        both = both && transform.attached_to(robot) == std::vector<nos::Entity>{ball, lamp};
        tag_if(both && transform.attach_parent(ball) == robot && !transform.attach_parent(robot) && !physics.is_simulating(ball),
               "Attached");
        timers.after(0.2f, [this] {
            rendering.set_visible(robot, false, false);
            tag_if(!rendering.is_visible(robot) && rendering.is_visible(ball) && rendering.is_visible(lamp), "HiddenAlone");
            rendering.set_visible(ball, false);
        });
        timers.after(0.4f, [this] {
            rendering.set_visible(robot, true);
            tag_if(rendering.is_visible(robot) && rendering.is_visible(ball), "ShownAll");
            transform.detach(ball);
            tag_if(physics.is_simulating(ball) && !transform.attach_parent(ball), "SimulatedAgain");
        });
        timers.after(0.6f, [this] {
            bool off = physics.set_simulating(ball, false) && !physics.is_simulating(ball);
            bool on = physics.set_simulating(lamp, true) && physics.is_simulating(lamp) && !transform.attach_parent(lamp);
            tag_if(off && on && !physics.set_simulating(self, true), "Switched");
        });
    }

private:
    void tag_if(bool right, const char* tag) {
        if (right) tags.add(self, tag);
    }
};

extern "C" const NosClass* const* carrier_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(Carrier)};
    *count = 1;
    return list;
}
