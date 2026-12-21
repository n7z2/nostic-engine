#pragma once
#include <nos/actor.hpp>

/// Keeps the game's flags and counts in a save slot (engine: `saves`), for a level's
/// events to call: a zone's Tell sends it save when something worth keeping happened
/// (a checkpoint), and with load_on_start the game goes on from there next time. Only
/// the flags and counts are saved for now: things stay where the level has them, so
/// the Apartment's leaves load_on_start off (its save would have the tape taken while
/// it lies on the table) until saves keep the inventory and places.
/// The player's saves are in their own folder for the game
/// (%LOCALAPPDATA%\<game>\SaveGames); the editor's Play has its own
/// (EditorSaveGames beside it).
class SaveSlot : public nos::Actor {
public:
    static constexpr bool ticks = false;

    /// The slot's name: English letters, digits, spaces, _ and -.
    std::string slot = "Slot 1";
    /// Loads the slot as play starts, if it holds a save.
    bool load_on_start = false;

    static void fields(nos::Fields<SaveSlot>& f) {
        f.add("slot", &SaveSlot::slot);
        f.add("load_on_start", &SaveSlot::load_on_start);
    }

    static void answers(nos::EventList& e) {
        e.add("save", "Saves the game's flags and counts in the slot");
        e.add("load", "Puts the slot's flags and counts in place of the game's");
        e.add("remove", "Deletes the slot's save");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
};
