#pragma once
#include <nos/actor.hpp>

#include "Item.h"

/// A thing in the level the player can take: `item` says which one it is, its name
/// shown in the prompt. Tag its object "Pickup", which Hands looks for. On the event
/// "look" it asks the Inventory to show it.
class Pickup : public nos::Actor {
public:
    static constexpr bool ticks = false;

    /// What it is: a file of assets/Items/. None: only something to carry.
    nos::DataRef<Item> item;
    /// Stays where it's placed until it's taken, also with Simulate physics on in its
    /// Properties (which then only says how heavy it is when it's dropped).
    bool still_until_taken = true;
    /// A flag of the game set when it's picked up or taken (engine: `game`), for
    /// zones that wait for it ("tape taken").
    std::string taken_flag;

    static void fields(nos::Fields<Pickup>& f) {
        f.add("item", &Pickup::item);
        f.add("still_until_taken", &Pickup::still_until_taken);
        f.add("taken_flag", &Pickup::taken_flag);
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
};
