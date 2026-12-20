#include "Pickup.h"

void Pickup::on_begin() {
    if (still_until_taken && physics.is_simulating(self)) physics.set_simulating(self, false);
}

void Pickup::on_event(const std::string& name, nos::Entity from) {
    // (Not an event of its own model's clips: "look" is Hands'.)
    if (name != "look" || from == self) return;
    // Sent on from here, so the Inventory knows which thing it's about.
    nos::Entity inventory = world.first_with_tag("Inventory");
    if (inventory) events.send(inventory, "look");
    else log.warning("there's no object with the class Inventory in the level to look at things with");
}
