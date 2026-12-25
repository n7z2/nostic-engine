#include "Hands.h"

#include <algorithm>

#include "Door.h"
#include "Inventory.h"
#include "Pickup.h"

void Hands::on_begin() {
    // E is an action, "Use", its key the project's (the mapping context
    // "Hands"): what reads it doesn't change when the key does.
    make_widget();
    shown.clear();
    look_shown.clear();
    held = nos::Entity();
    pressing = false;
}

void Hands::make_widget() {
    const nos::Colour bone{0.92f, 0.92f, 0.88f};
    shown_root = widgets.add(widgets.create_on_screen(), nos::WidgetType::Canvas, "Hands");
    widgets.set_anchor(shown_root, nos::Anchor::Stretch);
    nos::Entity crosshair = widgets.add(shown_root, nos::WidgetType::Image, "Crosshair");
    widgets.set_anchor(crosshair, nos::Anchor::Centre);
    widgets.set_size(crosshair, crosshair_size, crosshair_size);
    widgets.set_colour(crosshair, {bone.r, bone.g, bone.b, 0.6f});
    auto add_text = [&](const std::string& name, float down, float size) {
        nos::Entity text = widgets.add(shown_root, nos::WidgetType::Text, name);
        widgets.set_anchor(text, nos::Anchor::Centre);
        widgets.set_position(text, 0.0f, down);
        widgets.set_font(text, "", size);
        widgets.set_colour(text, bone);
        widgets.set_shadow(text, 2.0f, 2.0f);
        return text;
    };
    prompt_text = add_text("Prompt", 56.0f, prompt_size);
    look_text = add_text("Look Prompt", 56.0f + prompt_size * 1.3f, prompt_size * 0.75f);
}

void Hands::on_tick(float) {
    // Nothing over a screen that has the game paused, nor while the player sees
    // through another camera (a cutscene's), and nothing done.
    bool waits = world.is_paused() || camera.seen_through();
    widgets.set_visible(shown_root, !waits);
    if (waits) return;
    if (held && !transform.get_of(held)) held = nos::Entity();  // removed by something else
    const Pickup* holding = held ? components.get<Pickup>(held) : nullptr;
    bool can_look = holding && holding->item;
    show_look_prompt(can_look);
    if (can_look && input.action_started("LookAt")) {
        events.send(held, "look");
        return;
    }
    if (use_panels()) {
        show_prompt({});
        return;
    }
    std::optional<nos::Hit> hit = look_at();
    Prompt prompt = prompt_for(hit);
    show_prompt(prompt);
    if (prompt.words.empty() || !input.action_started("Use")) {
        return;
    }
    if (held) {
        put_down();
    } else if (tags.has(hit->object, "Pickup")) {
        const Pickup* pickup = components.get<Pickup>(hit->object);
        if (pickup && pickup->item && pickup->item->kept) events.send(hit->object, "look");
        else pick_up(hit->object);
    } else {
        events.send(hit->object, "use");
    }
}

void Hands::reach_line(nos::Vec3& start, nos::Vec3& end) {
    placing::ViewLine line = placing::view_line(camera, transform, world.player_pawn());
    start = line.start;
    end = line.start + line.ahead * reach;
}

std::optional<nos::Hit> Hands::look_at() {
    nos::Vec3 start, end;
    reach_line(start, end);
    // The player is left out; a held thing doesn't collide, so the ray goes past it.
    std::optional<nos::Hit> hit = physics.cast_ray(start, end, {world.player_pawn()});
    if (!hit || held) return hit;
    for (const char* used : {"Pickup", "Door", "Usable"}) {
        if (tags.has(hit->object, used)) return hit;
    }
    if (nos::Entity near = pickup_near(hit->point, start)) hit->object = near;
    return hit;
}

nos::Entity Hands::pickup_near(nos::Vec3 point, nos::Vec3 start) {
    nos::Entity nearest;
    float nearest_by = 0.0f;
    if (aim_help <= 0.0f) return nearest;
    for (nos::Entity thing : physics.overlap_box(point, nos::Vec3(aim_help, aim_help, aim_help))) {
        auto bounds = transform.bounds_of(thing);
        if (!bounds || !tags.has(thing, "Pickup")) continue;
        // Not through a thin wall or table top.
        auto between = physics.cast_ray(start, bounds->center, {world.player_pawn()});
        if (between && between->object != thing) continue;
        float by = (bounds->center - point).length();
        if (!nearest || by < nearest_by) {
            nearest = thing;
            nearest_by = by;
        }
    }
    return nearest;
}

bool Hands::use_panels() {
    // Use let go anywhere lets go of the pointer's button too.
    if (pressing && !input.is_action_down("Use")) {
        widgets.release_pointer();
        pressing = false;
    }
    if (held) return false;  // hands full
    nos::Vec3 start, end;
    reach_line(start, end);
    if (!widgets.aim_pointer(start, end, {world.player_pawn()})) return false;
    if (input.action_started("Use")) {
        widgets.press_pointer();
        pressing = true;
    }
    return true;
}

Hands::Prompt Hands::prompt_for(const std::optional<nos::Hit>& hit) {
    if (!hit) return {};
    if (held) {
        // Only on something facing up (a table, the floor) with room for it.
        auto room = placing::room_on(physics, *hit, lying, held, put_down_lift);
        if (!room) return {};
        put_down_at = *room;
        return {"Put down"};
    }
    if (tags.has(hit->object, "Pickup")) {
        const Pickup* pickup = components.get<Pickup>(hit->object);
        if (!pickup || !pickup->item) return {"Pick up"};
        return {(pickup->item->kept ? "Take " : "Pick up ") + pickup->item->name};
    }
    if (tags.has(hit->object, "Door")) return prompt_for_door(hit->object);
    if (tags.has(hit->object, "Usable")) return {"Use"};
    return {};
}

Hands::Prompt Hands::prompt_for_door(nos::Entity door) {
    if (tags.has(door, "Open")) return {"Close"};
    if (!tags.has(door, "Locked")) return {"Open"};
    const Door* locked = components.get<Door>(door);
    const Inventory* inventory = components.get<Inventory>(world.first_with_tag("Inventory"));
    if (locked && locked->opens_with(inventory)) return {"Unlock with " + locked->key->name};
    return {"Locked", false};
}

std::string Hands::with_key(const std::string& action, const std::string& words) {
    std::vector<std::string> keys = input.keys_for_action(action);
    return keys.empty() ? words : "[" + keys.front() + "] " + words;
}

void Hands::show_prompt(const Prompt& prompt) {
    std::string text = prompt.words;
    if (!text.empty() && prompt.with_key) text = with_key("Use", text);
    if (text == shown) return;
    shown = text;
    widgets.set_text(prompt_text, text);
}

void Hands::show_look_prompt(bool can_look) {
    std::string text;
    if (can_look && !input.keys_for_action("LookAt").empty()) text = with_key("LookAt", "Look at");
    if (text == look_shown) return;
    look_shown = text;
    widgets.set_text(look_text, text);
}

nos::Vec3 Hands::grip_from(nos::Entity thing, const nos::Transform& view) {
    std::vector<std::string> points = transform.attach_points(thing);
    if (grip_point.empty() || std::find(points.begin(), points.end(), grip_point) == points.end()) return {};
    auto at = transform.get_of(thing);
    auto grip = transform.attach_point(thing, grip_point);
    if (!at || !grip) return {};
    return view.rotation.inverse() * (grip->translation - at->translation);
}

void Hands::pick_up(nos::Entity thing) {
    nos::Entity view = camera.object();
    auto seen_from = transform.get_of(view);
    if (!transform.get_of(thing) || !seen_from) return;
    held = thing;
    // Its size as it lies, to find room for it when it's put down.
    lying = placing::lying_now(transform, thing);
    // Not colliding while carried: the player doesn't bump into it, rays miss it.
    physics.set_collision_enabled(thing, false);
    // Held below the middle of the view by its grip, turned the way it was and as big.
    nos::Transform offset;
    offset.translation = nos::Vec3(0.0f, -hold_below, -hold_distance) - grip_from(thing, *seen_from);
    transform.attach_to(thing, view, "", offset, {nos::AttachRule::Snap, nos::AttachRule::Keep, nos::AttachRule::Keep});
    sound.play(pick_up_sound);
    const Pickup* pickup = components.get<Pickup>(thing);
    if (pickup && !pickup->taken_flag.empty()) game.set_flag(pickup->taken_flag);
}

void Hands::put_down() {
    transform.detach(held);
    if (auto at = transform.get_of(held)) {
        at->translation = put_down_at;
        at->rotation = lying.rotation;
        transform.set_of(held, *at);
    }
    physics.set_collision_enabled(held, true);
    // From where it lands, not from the hands.
    sound.play_with(nos::SoundSource::once(put_down_sound), nos::SoundPlace::at(put_down_at));
    held = nos::Entity();
}
