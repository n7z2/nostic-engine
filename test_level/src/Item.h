#pragma once
#include <nos/actor.hpp>

/// What something the player can take is: one file per thing in assets/Items/. A
/// Pickup in the level says which it is, a Door which one opens it.
struct Item : nos::GameData {
    /// As the player reads it.
    std::string name;
    /// A line or two about it, read while looking at it.
    std::string description;
    /// Its small picture in the inventory; without one, its model stands there.
    std::string picture;
    /// The thing itself, to turn around and look at.
    std::string model;
    /// Goes into the inventory. Off, it's carried in the hands and put down again.
    bool kept = false;
    /// How far round it's turned when it's first looked at, so its front is seen.
    float first_yaw = 0.0f;
    /// How far its top is turned towards the player then.
    float first_pitch = 0.0f;

    static void fields(nos::Fields<Item>& f) {
        f.add("name", &Item::name);
        f.add("description", &Item::description);
        f.add("picture", &Item::picture).asset(nos::AssetKind::Texture);
        f.add("model", &Item::model).asset(nos::AssetKind::Model);
        f.add("kept", &Item::kept);
        f.add("first_yaw", &Item::first_yaw).units(nos::Unit::Degrees);
        f.add("first_pitch", &Item::first_pitch).units(nos::Unit::Degrees);
    }
};
