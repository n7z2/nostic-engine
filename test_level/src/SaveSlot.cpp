#include "SaveSlot.h"

void SaveSlot::on_begin() {
    if (load_on_start && saves.exists(slot)) saves.load(slot);
}

void SaveSlot::on_event(const std::string& name, nos::Entity) {
    // The engine says in the log why one couldn't be done.
    if (name == "save") {
        saves.save(slot);
    } else if (name == "load") {
        saves.load(slot);
    } else if (name == "remove") {
        saves.remove(slot);
    }
}
