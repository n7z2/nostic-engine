#include "SaveSlot.h"

namespace {
/// The name of one number of the place: "Save: Place x".
std::string part(const char* of) { return std::string(SaveSlot::saved_place) + " " + of; }
}  // namespace

void SaveSlot::on_begin() {
    if (load_on_start && saves.exists(slot)) saves.load(slot);
    if (game.flag(continuing)) {
        game.set_flag(continuing, false);
        put_player_back();
    }
}

void SaveSlot::on_event(const std::string& name, nos::Entity) {
    // The engine says in the log why one couldn't be done.
    if (name == "save") {
        keep_place();
        saves.save(slot);
    } else if (name == "load") {
        saves.load(slot);
    } else if (name == "remove") {
        saves.remove(slot);
    }
}

void SaveSlot::keep_place() {
    game.set_text(saved_level, world.level());
    auto place = transform.get_of(world.player_pawn());
    if (!place) return;
    game.set_number(part("x"), place->translation.x);
    game.set_number(part("y"), place->translation.y);
    game.set_number(part("z"), place->translation.z);
    game.set_number(part("turn x"), place->rotation.x);
    game.set_number(part("turn y"), place->rotation.y);
    game.set_number(part("turn z"), place->rotation.z);
    game.set_number(part("turn w"), place->rotation.w);
    game.set_flag(saved_place);
}

void SaveSlot::put_player_back() {
    nos::Entity player = world.player_pawn();
    if (!player || !game.flag(saved_place) || game.text(saved_level) != world.level()) return;
    nos::Transform to = transform.get_of(player).value_or(nos::Transform{});
    to.translation = {game.number(part("x")), game.number(part("y")), game.number(part("z"))};
    to.rotation = {game.number(part("turn x")), game.number(part("turn y")), game.number(part("turn z")), game.number(part("turn w"))};
    transform.teleport(player, to);
}
