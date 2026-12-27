#pragma once
#include <functional>
#include <string>
#include <vector>
#include <nos/actor.hpp>

#include "Item.h"
#include "Placing.h"

/// What the player keeps, and looking at things. Put it on an object of its own (the
/// Apartment's "Inventory", an Empty next to the Player); it tags itself "Inventory",
/// so others find it (Pickup sends it "look", a Door asks whether it `has` its key).
///
/// Two screens, one at a time, each with the game paused and the mouse for it, and only
/// opened when no other screen has the game paused (the options menu does the same):
/// - looking at one thing, on the event "look" from its Pickup: its model in the middle,
///   turned by dragging and zoomed with the wheel, its name and description. The thing
///   in the level is hidden meanwhile. A kept one is taken or put back, else it's only
///   looked at.
/// - the inventory: what's kept, nine to a page, the chosen one large and turning; chosen
///   with the mouse, the arrow keys or the keys the player walks with. It's looked at or
///   put down in front of the player: on what's there, or let go of to fall.
///
/// A kept thing stays the object it is in the level, hidden and not solid, until it's put
/// down. Stop puts everything back where it was. The names of the kept things are in the
/// game's values (engine: `game`, the text `carried`), so a save keeps them: as play
/// starts, those named there that the level has are taken again (a game continued from
/// a save, another level opened while carrying them).
///
/// Its keys are the actions "OpenInventory", "LookAt" and "PutDown" (and Hands' "Use") in
/// the mapping context "Inventory". The project's (Project Settings > Input) count; for
/// an action the project has no key for, the one given here is bound as play starts.
class Inventory : public nos::Actor {
public:
    /// Its screens work while they have the game paused.
    static constexpr bool ticks_when_paused = true;

    /// Opens and closes the inventory, unless the project binds OpenInventory.
    std::string open_key = "I";
    /// Looks at what's in the hands, unless the project binds LookAt.
    std::string look_key = "R";
    /// Puts the chosen thing down, unless the project binds PutDown.
    std::string put_down_key = "G";
    /// How fast the chosen thing turns.
    float spin = 40.0f;
    /// How far above a surface a thing is put down.
    float put_down_lift = 0.02f;
    /// Played as a thing is taken: a sound file or folder.
    std::string take_sound;
    /// Played where a thing is put down: a sound file or folder.
    std::string put_down_sound;
    /// The game's text the names of the kept things are in, one to a line.
    std::string carried = "Inventory: Carried";

    static void fields(nos::Fields<Inventory>& f) {
        f.add("open_key", &Inventory::open_key);
        f.add("look_key", &Inventory::look_key);
        f.add("put_down_key", &Inventory::put_down_key);
        f.add("spin", &Inventory::spin).units(nos::Unit::DegreesPerSecond);
        f.add("put_down_lift", &Inventory::put_down_lift).units(nos::Unit::Metres);
        f.add("take_sound", &Inventory::take_sound).asset(nos::AssetKind::Sound);
        f.add("put_down_sound", &Inventory::put_down_sound).asset(nos::AssetKind::Sound);
        f.add("carried", &Inventory::carried);
    }

    void on_begin() override;
    void on_event(const std::string& name, nos::Entity from) override;
    void on_tick(float dt) override;

    /// Whether one of `item` is kept, for a Door.
    bool has(const nos::DataRef<Item>& item) const;

private:
    enum class Screen { None, Looking, Kept };

    /// A thing that's kept: the object it is, and how it lay.
    struct Thing {
        nos::Entity object;
        nos::DataRef<Item> item;
        placing::Lying lying;
        /// Physics moved it before it was taken.
        bool simulated = false;
    };
    /// Where one item is shown: its model, or its picture.
    struct View {
        nos::Entity model;
        nos::Entity picture;
    };
    /// A square of the inventory, showing one thing.
    struct Slot {
        nos::Entity button;
        View view;
    };

    /// What a button of a screen does, with the action whose key does the same.
    struct Choice {
        Screen on;
        std::string name;
        std::string action;
        std::string words;
        void (Inventory::*act)();
    };
    /// A screen's row of buttons, made anew as it opens: only what can be done.
    struct Buttons {
        nos::Entity row;
        std::vector<nos::Entity> shown;
    };

    std::vector<Thing> kept;
    /// The chosen one of `kept`.
    size_t chosen = 0;
    Screen screen = Screen::None;

    /// What's looked at, whether it's one that's kept already, and whether the object in
    /// the level was shown before.
    nos::Entity looked_at;
    nos::DataRef<Item> looked_item;
    bool from_kept = false;
    bool was_visible = true;

    // The screen of one thing.
    nos::Entity look_root;
    View look_view;
    nos::Entity look_name;
    nos::Entity look_words;
    Buttons look_buttons;
    // The inventory's.
    nos::Entity kept_root;
    std::vector<Slot> slots;
    nos::Entity pages;
    nos::Entity page_text;
    View large_view;
    nos::Entity chosen_name;
    nos::Entity chosen_words;
    Buttons kept_buttons;
    nos::Entity message;

    /// Binds `key` to `action` if the project has no key for it.
    void bind_if_free(const std::string& action, const std::string& key);
    /// `key` went down, also while a screen has the keys.
    bool is_key_pressed(const std::string& key) const;
    /// The keys bound to `action` that count on a screen: not the left mouse button, which
    /// turns the model and clicks there, whatever the player bound it to.
    std::vector<std::string> screen_keys(const std::string& action) const;
    /// A key bound to `action` did.
    bool pressed(const std::string& action) const;
    /// "[E] TAKE": `words` after the key bound to `action` now.
    std::string with_key(const std::string& action, const std::string& words) const;

    /// Shows this screen, or none: the first pauses the game and gives the screen the
    /// mouse and keys, none gives them back.
    void show(Screen now);

    /// A hidden screen of its own over the game, dark behind what's on it.
    nos::Entity add_screen(const std::string& name);
    nos::Entity add_column(nos::Entity parent, const std::string& name, float gap);
    nos::Entity add_row(nos::Entity parent, const std::string& name, float gap);
    nos::Entity add_text(nos::Entity parent, const std::string& name, float size);
    nos::Entity add_button(nos::Entity parent, const std::string& name, const std::string& words, float size,
                           std::function<void()> clicked);
    void show_buttons(Buttons& buttons, const std::vector<Choice>& choices);
    View add_view(nos::Entity parent, const std::string& name, float width, float height);
    void make_look_screen();
    void make_kept_screen();
    /// `item` in `view`: its model, or its picture without one; `small`, the other way
    /// round. Nothing for none.
    void show_item(const View& view, const Item* item, bool small);

    void look_at(nos::Entity object, const nos::DataRef<Item>& item, bool is_kept);
    /// What's looked at lies in the level and goes into the inventory.
    bool can_take() const;
    void take();
    /// Back to the inventory or the game, the thing as it was.
    void put_back();

    void open_kept();
    void close();
    /// Shows what's kept and the chosen one.
    void show_kept();
    /// The first of `kept` on the page the chosen one is on.
    size_t first_on_page() const;
    void choose(size_t index);
    void turn_page(int by);
    /// Moves the choice by the arrow keys, or the ones the player walks with, pressed now.
    void choose_with_keys();
    void look_at_chosen();
    void put_down_chosen();
    /// Forgets what something else removed from the level.
    void forget_removed();
    /// Keeps `object`, hidden and not solid, as `item`.
    void keep(nos::Entity object, const nos::DataRef<Item>& item);
    /// The kept things' names into the game's values.
    void remember_carried();
    /// Takes again what the game's values say is carried.
    void take_carried();
};
