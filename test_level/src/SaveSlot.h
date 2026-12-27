#pragma once
#include <nos/actor.hpp>

/// Keeps the game in a save slot (engine: `saves`), for a level's events to call: a
/// zone's Tell sends it save when something worth keeping happened (a checkpoint).
/// A save holds the game's values (engine: `game`): its flags and counts, the level
/// the player is in and where they stand and face (put there as numbers and text as
/// it saves), and what the Inventory carries (which keeps that in the values itself).
/// The main menu's CONTINUE loads the slot and opens the level it was made in; there,
/// this puts the player back where they saved as play starts. Things the player moved
/// and doors stay as the level has them.
/// The player's saves are in their own folder for the game
/// (%LOCALAPPDATA%\<game>\SaveGames); the editor's Play has its own
/// (EditorSaveGames beside it).
class SaveSlot : public nos::Actor {
public:
    static constexpr bool ticks = false;

    /// The game's values it keeps the player's level and place in, and the flag the
    /// main menu sets for a game continued from a save (taken off once used).
    static constexpr const char* saved_level = "Save: Level";
    static constexpr const char* saved_place = "Save: Place";
    static constexpr const char* continuing = "Save: Continuing";

    /// The slot's name: English letters, digits, spaces, _ and -.
    std::string slot = "Slot 1";
    /// Loads the slot as play starts, if it holds a save.
    bool load_on_start = false;

    static void fields(nos::Fields<SaveSlot>& f) {
        f.add("slot", &SaveSlot::slot);
        f.add("load_on_start", &SaveSlot::load_on_start);
    }

    static void answers(nos::EventList& e) {
        e.add("save", "Saves the game in the slot: its values, the level and where the player is");
        e.add("load", "Puts the slot's values in place of the game's");
        e.add("remove", "Deletes the slot's save");
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;

private:
    /// The player's place into the game's values, with the level.
    void keep_place();
    /// The player back where the values say, if they were saved in this level.
    void put_player_back();
};
