#pragma once
#include <nos/actor.hpp>

#include "Placing.h"

/// The player's hands: what E does with what the player looks at, chosen by its
/// tags. The Apartment's HUD class (Level Settings > Game), so the engine makes it on
/// an object of its own as play starts (it could also be put on one in the level): it
/// works for whoever world.player_pawn() is, while the player's class is
/// PlayerCharacter. Makes its own widget over the view from code:
/// a crosshair in the middle and "[E] ..." under it (the text element "Prompt"), all
/// hidden while a screen has the game paused, and while the player sees through
/// another camera (camera.seen_through, as a cutscene cuts to one), when
/// it does nothing either.
///
/// - "Pickup": picked up and held in front of the view, attached to it, until E
///   puts it down on a surface facing up with room for it. With the class Pickup the
///   prompt has its item's name; one that's kept is looked at instead (sent "look"),
///   and taken from there into the Inventory. What's held is looked at with the
///   action "LookAt".
/// - "Door": sent "use"; "Open" or "Close" by whether it's tagged "Open". Tagged
///   "Locked", it says so, or which key the player has for it.
/// - "Usable": sent "use", for any class of the game that does something on E.
/// - A Panel's widgets (a keypad): the widget pointer is aimed where the player
///   looks, and E presses its buttons like a mouse button.
///
/// E is the action "Use", its key the project's (Project Settings > Input, the
/// mapping context "Hands"); the prompt shows the key bound to it now.
///
/// Written from general engine functions (input actions, camera.view_point, physics.cast_ray,
/// tags, components.get, camera.object, transform.attach, bounds_of, physics.overlap_box,
/// set_collision_enabled, widgets.create_on_screen / add / set_text,
/// widgets.aim_pointer / press_pointer / release_pointer): the engine has no E
/// of its own.
class Hands : public nos::Actor {
public:
    /// To hide its widget while a screen has the game paused; it does nothing else then.
    static constexpr bool ticks_when_paused = true;

    /// How far away things can be used.
    float reach = 2.5f;
    /// How near the crosshair has to be to a thing to pick up, metres: so a small one, or
    /// one with a hole in it, needn't be hit exactly.
    float aim_help = 0.05f;
    /// The prompt's height, in pixels of a 480-line picture.
    float prompt_size = 22.0f;
    /// The crosshair's side, in pixels of a 480-line picture.
    float crosshair_size = 3.0f;
    /// How far in front of the eyes a held thing is.
    float hold_distance = 0.55f;
    /// How far below the eyes a held thing is.
    float hold_below = 0.2f;
    /// The point of a thing's model it's held by, if it has one (added in the Model tab);
    /// else it's held by where it is.
    std::string grip_point = "Grip";
    /// How far above the surface a thing is put down.
    float put_down_lift = 0.02f;
    /// Played as a thing is picked up.
    std::string pick_up_sound;
    /// Played where a thing is put down.
    std::string put_down_sound;

    static void fields(nos::Fields<Hands>& f) {
        f.add("reach", &Hands::reach).units(nos::Unit::Metres).clamp_min(0);
        f.add("aim_help", &Hands::aim_help).units(nos::Unit::Metres).clamp_min(0);
        f.add("prompt_size", &Hands::prompt_size).units(nos::Unit::Pixels).clamp_min(1);
        f.add("crosshair_size", &Hands::crosshair_size).units(nos::Unit::Pixels).clamp_min(0);
        f.add("hold_distance", &Hands::hold_distance).units(nos::Unit::Metres);
        f.add("hold_below", &Hands::hold_below).units(nos::Unit::Metres);
        f.add("grip_point", &Hands::grip_point);
        f.add("put_down_lift", &Hands::put_down_lift).units(nos::Unit::Metres);
        f.add("pick_up_sound", &Hands::pick_up_sound).asset(nos::AssetKind::Sound);
        f.add("put_down_sound", &Hands::put_down_sound).asset(nos::AssetKind::Sound);
    }

    void on_begin() override;
    void on_tick(float dt) override;

private:
    /// What E does with what's looked at.
    struct Prompt {
        /// "" for nothing.
        std::string words;
        /// The key is shown before it; not for what only tells something ("Locked").
        bool with_key = true;
    };

    /// All of the widget.
    nos::Entity shown_root;
    /// The text element saying what E does, and what it says.
    nos::Entity prompt_text;
    std::string shown;
    /// The one under it: what's held can be looked at.
    nos::Entity look_text;
    std::string look_shown;
    /// What's carried, how it lay before, and where it would go down now.
    nos::Entity held;
    placing::Lying lying;
    nos::Vec3 put_down_at;

    /// Use is down on a panel's widgets.
    bool pressing = false;

    /// The line the player looks along, as far as they reach.
    void reach_line(nos::Vec3& start, nos::Vec3& end);
    /// What the player looks at, within reach; a thing to pick up also close beside it.
    std::optional<nos::Hit> look_at();
    /// The thing to pick up nearest to `point`, within aim_help and in sight from `start`.
    nos::Entity pickup_near(nos::Vec3 point, nos::Vec3 start);
    /// Aims the widget pointer at a panel looked at and presses it with E;
    /// whether it's on one.
    bool use_panels();
    /// What E would do now.
    Prompt prompt_for(const std::optional<nos::Hit>& hit);
    Prompt prompt_for_door(nos::Entity door);
    /// The crosshair and the prompts, over the player's view.
    void make_widget();
    void show_prompt(const Prompt& prompt);
    /// "[R] Look at" while an item is held.
    void show_look_prompt(bool can_look);
    /// `words` after the key bound to `action` now, so it follows a rebinding.
    std::string with_key(const std::string& action, const std::string& words);
    /// From where `thing` is to what it's held by, the point `grip_point` of its model, as
    /// seen from `view`; nothing if it has none.
    nos::Vec3 grip_from(nos::Entity thing, const nos::Transform& view);
    void pick_up(nos::Entity thing);
    void put_down();
};
