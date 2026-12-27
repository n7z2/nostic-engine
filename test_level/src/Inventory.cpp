#include "Inventory.h"

#include <algorithm>

#include "Pickup.h"

namespace {
const nos::Colour bone{0.92f, 0.92f, 0.88f};
const nos::Colour dim{0.75f, 0.75f, 0.7f};
const nos::Colour backdrop{0.02f, 0.02f, 0.03f, 0.985f};
const nos::Colour slot_colour{0.1f, 0.1f, 0.11f};
const nos::Colour slot_edge{0.3f, 0.3f, 0.3f};
const nos::Colour chosen_edge{0.8f, 0.2f, 0.15f};
const nos::Colour warning{0.95f, 0.4f, 0.32f};
const char* const context = "Inventory";
constexpr size_t columns = 3;
constexpr size_t per_page = 9;
constexpr float slot_size = 74.0f;
}  // namespace

void Inventory::on_begin() {
    kept.clear();
    chosen = 0;
    screen = Screen::None;
    tags.add(self, "Inventory");
    input.add_context(context);
    bind_if_free("OpenInventory", open_key);
    bind_if_free("LookAt", look_key);
    bind_if_free("PutDown", put_down_key);
    make_look_screen();
    make_kept_screen();
    take_carried();
}

void Inventory::bind_if_free(const std::string& action, const std::string& key) {
    if (!key.empty() && input.keys_for_action(action).empty()) input.bind_key(context, action, key);
}

bool Inventory::has(const nos::DataRef<Item>& item) const {
    return item && std::any_of(kept.begin(), kept.end(), [&](const Thing& thing) { return thing.item == item; });
}

void Inventory::on_event(const std::string& name, nos::Entity from) {
    // Not over another screen, which may have opened since this was sent.
    if (name != "look" || world.is_paused()) return;
    const Pickup* pickup = components.get<Pickup>(from);
    if (pickup && pickup->item) look_at(from, pickup->item, false);
}

void Inventory::on_tick(float) {
    switch (screen) {
        case Screen::None:
            if (world.is_paused()) return;
            forget_removed();
            if (input.action_started("OpenInventory")) open_kept();
            return;
        case Screen::Looking:
            if (pressed("Use")) {
                if (can_take()) take();
                else put_back();
            } else if (pressed("LookAt") || is_key_pressed("Escape")) {
                put_back();
            }
            return;
        case Screen::Kept:
            if (pressed("OpenInventory") || is_key_pressed("Escape")) close();
            else if (pressed("Use")) look_at_chosen();
            else if (pressed("PutDown")) put_down_chosen();
            else choose_with_keys();
            return;
    }
}

// --- Keys and the screens ---

bool Inventory::is_key_pressed(const std::string& key) const {
    // While a screen has the keys the game reads none, its actions neither.
    std::vector<std::string> now = input.keys_just_pressed();
    return std::find(now.begin(), now.end(), key) != now.end();
}

std::vector<std::string> Inventory::screen_keys(const std::string& action) const {
    std::vector<std::string> keys = input.keys_for_action(action);
    keys.erase(std::remove(keys.begin(), keys.end(), "MouseLeft"), keys.end());
    return keys;
}

bool Inventory::pressed(const std::string& action) const {
    std::vector<std::string> keys = screen_keys(action);
    return std::any_of(keys.begin(), keys.end(), [this](const std::string& key) { return is_key_pressed(key); });
}

std::string Inventory::with_key(const std::string& action, const std::string& words) const {
    std::vector<std::string> keys = screen_keys(action);
    return keys.empty() ? words : "[" + keys.front() + "] " + words;
}

void Inventory::show(Screen now) {
    bool was_open = screen != Screen::None, is_open = now != Screen::None;
    screen = now;
    widgets.set_visible(look_root, screen == Screen::Looking);
    widgets.set_visible(kept_root, screen == Screen::Kept);
    if (was_open == is_open) return;
    // As the options menu: the game waits, the mouse and keys are the screen's.
    world.set_paused(is_open);
    input.set_mode(is_open ? nos::InputMode::Widgets : nos::InputMode::Game);
    input.set_mouse_cursor_visible(is_open);
}

nos::Entity Inventory::add_text(nos::Entity parent, const std::string& name, float size) {
    nos::Entity words = widgets.add(parent, nos::WidgetType::Text, name);
    widgets.set_font(words, "", size);
    widgets.set_colour(words, bone);
    widgets.set_alignment(words, nos::Align::Centre, nos::Align::Centre);
    return words;
}

nos::Entity Inventory::add_button(nos::Entity parent, const std::string& name, const std::string& words, float size,
                                  std::function<void()> clicked) {
    nos::Entity button = widgets.add(parent, nos::WidgetType::Button, name);
    widgets.set_padding(button, 10.0f, 3.0f, 10.0f, 3.0f);
    widgets.set_button_colours(button, slot_colour, {0.3f, 0.3f, 0.32f}, {0.15f, 0.15f, 0.17f});
    widgets.set_edge(button, 1.0f, slot_edge);
    widgets.on_clicked(button, std::move(clicked));
    widgets.set_text(add_text(button, name + " Text", size), words);
    return button;
}

nos::Entity Inventory::add_screen(const std::string& name) {
    // Over the prompts and the camcorder, under the options menu.
    nos::Entity back = widgets.add(widgets.create_on_screen(5), nos::WidgetType::Box, name);
    widgets.set_anchor(back, nos::Anchor::Stretch);
    widgets.set_colour(back, backdrop);
    widgets.set_visible(back, false);
    return back;
}

nos::Entity Inventory::add_column(nos::Entity parent, const std::string& name, float gap) {
    nos::Entity column = widgets.add(parent, nos::WidgetType::Column, name);
    widgets.set_alignment(column, nos::Align::Centre, nos::Align::Centre);
    widgets.set_gap(column, 0.0f, gap);
    return column;
}

nos::Entity Inventory::add_row(nos::Entity parent, const std::string& name, float gap) {
    nos::Entity row = widgets.add(parent, nos::WidgetType::Row, name);
    widgets.set_alignment(row, nos::Align::Centre, nos::Align::Start);
    widgets.set_gap(row, gap, 0.0f);
    return row;
}

Inventory::View Inventory::add_view(nos::Entity parent, const std::string& name, float width, float height) {
    View view;
    nos::Entity both = widgets.add(parent, nos::WidgetType::Overlay, name);
    widgets.set_size(both, width, height);
    widgets.set_alignment(both, nos::Align::Centre, nos::Align::Centre);
    view.picture = widgets.add(both, nos::WidgetType::Image, name + " Picture");
    view.model = widgets.add(both, nos::WidgetType::Model, name + " Model");
    for (nos::Entity part : {view.picture, view.model}) {
        widgets.set_alignment(part, nos::Align::Centre, nos::Align::Centre);
        widgets.set_size(part, width, height);
        widgets.set_visible(part, false);
    }
    float side = std::min(width, height);
    widgets.set_size(view.picture, side, side);
    return view;
}

void Inventory::show_item(const View& view, const Item* item, bool small) {
    bool model = item && !item->model.empty() && !(small && !item->picture.empty());
    bool picture = item && !model && !item->picture.empty();
    widgets.set_model(view.model, model ? item->model : "");
    widgets.set_visible(view.model, model);
    if (model) widgets.set_model_turn(view.model, item->first_yaw, item->first_pitch);
    if (picture) widgets.set_image(view.picture, item->picture);
    widgets.set_visible(view.picture, picture);
}

void Inventory::make_look_screen() {
    look_root = add_screen("Look");
    nos::Entity column = add_column(look_root, "Looking", 8.0f);
    look_view = add_view(column, "Looked At", 420.0f, 290.0f);
    widgets.set_model_mouse(look_view.model, 1.0f, 1.0f);
    widgets.set_model_limits(look_view.model, -90.0f, 90.0f, 0.7f, 3.0f);
    look_name = add_text(column, "Looked At Name", 22.0f);
    look_words = add_text(column, "Looked At Words", 14.0f);
    widgets.set_colour(look_words, dim);
    widgets.set_text_alignment(look_words, nos::Align::Centre);
    widgets.set_size(look_words, 540.0f, 40.0f);  // wide enough to read, wraps there
    look_buttons.row = add_row(column, "Look Buttons", 12.0f);
}

void Inventory::show_buttons(Buttons& buttons, const std::vector<Choice>& choices) {
    for (nos::Entity old : buttons.shown) widgets.remove(old);
    buttons.shown.clear();
    for (const Choice& choice : choices) {
        // Clicked in the frame its screen closed, it does nothing.
        auto clicked = [this, on = choice.on, act = choice.act] {
            if (screen == on) (this->*act)();
        };
        buttons.shown.push_back(add_button(buttons.row, choice.name, with_key(choice.action, choice.words), 16.0f, clicked));
    }
}

void Inventory::make_kept_screen() {
    kept_root = add_screen("Kept");
    nos::Entity column = add_column(kept_root, "Kept Lines", 10.0f);
    widgets.set_text(add_text(column, "Kept Title", 20.0f), "INVENTORY");
    nos::Entity main = add_row(column, "Kept Main", 24.0f);

    // The things, nine to a page.
    nos::Entity left = add_column(main, "Kept Left", 8.0f);
    nos::Entity grid = widgets.add(left, nos::WidgetType::Grid, "Slots");
    widgets.set_columns(grid, columns);
    widgets.set_gap(grid, 6.0f, 6.0f);
    slots.clear();
    for (size_t i = 0; i < per_page; ++i) {
        std::string name = "Slot " + std::to_string(i + 1);
        Slot slot;
        slot.button = widgets.add(grid, nos::WidgetType::Button, name);
        widgets.set_size(slot.button, slot_size, slot_size);
        widgets.set_padding(slot.button, 0.0f, 0.0f, 0.0f, 0.0f);
        widgets.set_button_colours(slot.button, slot_colour, {0.2f, 0.2f, 0.22f}, {0.15f, 0.15f, 0.17f});
        slot.view = add_view(slot.button, name + " Thing", slot_size - 8.0f, slot_size - 8.0f);
        // Clicked again, the chosen one is looked at.
        widgets.on_clicked(slot.button, [this, i] {
            size_t index = first_on_page() + i;
            if (screen != Screen::Kept || index >= kept.size()) return;
            if (index == chosen) look_at_chosen();
            else choose(index);
        });
        slots.push_back(slot);
    }
    pages = add_row(left, "Pages", 10.0f);
    add_button(pages, "Page Before", "<", 14.0f, [this] { turn_page(-1); });
    page_text = add_text(pages, "Page", 14.0f);
    add_button(pages, "Page After", ">", 14.0f, [this] { turn_page(1); });

    // The chosen one, large.
    nos::Entity right = add_column(main, "Kept Right", 6.0f);
    large_view = add_view(right, "Chosen", 250.0f, 190.0f);
    chosen_name = add_text(right, "Chosen Name", 18.0f);
    chosen_words = add_text(right, "Chosen Words", 12.0f);
    widgets.set_colour(chosen_words, dim);
    widgets.set_text_alignment(chosen_words, nos::Align::Centre);
    // As tall for any of them, so nothing moves when another is chosen.
    widgets.set_size(chosen_words, 250.0f, 48.0f);

    kept_buttons.row = add_row(column, "Kept Buttons", 12.0f);
    message = add_text(column, "Kept Message", 14.0f);
    widgets.set_colour(message, warning);
}

// --- Looking at one thing ---

void Inventory::look_at(nos::Entity object, const nos::DataRef<Item>& item, bool is_kept) {
    looked_at = object;
    looked_item = item;
    from_kept = is_kept;
    if (!from_kept) {
        // It's here now, not there; a kept one is hidden already.
        was_visible = rendering.is_visible(object);
        rendering.set_visible(object, false);
    }
    show_item(look_view, item.get(), false);
    widgets.set_model_zoom(look_view.model, 1.0f);
    widgets.set_text(look_name, item->name);
    widgets.set_text(look_words, item->description);
    std::vector<Choice> choices;
    if (can_take()) choices.push_back({Screen::Looking, "Take", "Use", "TAKE", &Inventory::take});
    choices.push_back({Screen::Looking, "Put Back", "LookAt", can_take() ? "PUT BACK" : "BACK", &Inventory::put_back});
    show_buttons(look_buttons, choices);
    show(Screen::Looking);
}

bool Inventory::can_take() const {
    return !from_kept && looked_item && looked_item->kept;
}

void Inventory::take() {
    if (transform.get_of(looked_at)) {
        keep(looked_at, looked_item);
        chosen = kept.size() - 1;
        sound.play(take_sound);
        const Pickup* pickup = components.get<Pickup>(looked_at);
        if (pickup && !pickup->taken_flag.empty()) game.set_flag(pickup->taken_flag);
    }
    show(Screen::None);
}

void Inventory::keep(nos::Entity object, const nos::DataRef<Item>& item) {
    // Off what it hung on, so it doesn't move along and is put down by itself.
    if (transform.attach_parent(object)) transform.detach(object);
    Thing thing;
    thing.object = object;
    thing.item = item;
    thing.lying = placing::lying_now(transform, object);
    thing.simulated = physics.is_simulating(object);
    // Still there, for when it's put down, but not seen, hit or falling.
    if (thing.simulated) physics.set_simulating(object, false);
    physics.set_collision_enabled(object, false);
    rendering.set_visible(object, false);
    kept.push_back(thing);
    remember_carried();
}

void Inventory::remember_carried() {
    std::string names;
    for (const Thing& thing : kept) {
        if (!names.empty()) names += "\n";
        names += world.name_of(thing.object);
    }
    game.set_text(carried, names);
}

void Inventory::take_carried() {
    std::string names = game.text(carried);
    size_t start = 0;
    while (start <= names.size() && !names.empty()) {
        size_t end = names.find('\n', start);
        std::string name = names.substr(start, end == std::string::npos ? std::string::npos : end - start);
        nos::Entity object = name.empty() ? nos::Entity() : world.find(name);
        const Pickup* pickup = object ? components.get<Pickup>(object) : nullptr;
        if (pickup && pickup->item) keep(object, pickup->item);
        if (end == std::string::npos) break;
        start = end + 1;
    }
    // What this level hasn't of them is no longer carried.
    remember_carried();
}

void Inventory::put_back() {
    if (!from_kept) rendering.set_visible(looked_at, was_visible);
    show(from_kept ? Screen::Kept : Screen::None);
}

// --- The inventory ---

void Inventory::forget_removed() {
    auto removed = [this](const Thing& thing) { return !transform.get_of(thing.object); };
    size_t before = kept.size();
    kept.erase(std::remove_if(kept.begin(), kept.end(), removed), kept.end());
    if (kept.size() != before) remember_carried();
    if (chosen >= kept.size()) chosen = kept.empty() ? 0 : kept.size() - 1;
}

void Inventory::open_kept() {
    std::vector<Choice> choices;
    if (!kept.empty()) {
        choices.push_back({Screen::Kept, "Look At Chosen", "Use", "LOOK AT", &Inventory::look_at_chosen});
        choices.push_back({Screen::Kept, "Put Down Chosen", "PutDown", "PUT DOWN", &Inventory::put_down_chosen});
    }
    choices.push_back({Screen::Kept, "Close Inventory", "OpenInventory", "CLOSE", &Inventory::close});
    show_buttons(kept_buttons, choices);
    show_kept();
    show(Screen::Kept);
}

void Inventory::close() {
    show(Screen::None);
}

size_t Inventory::first_on_page() const {
    return chosen / per_page * per_page;
}

void Inventory::show_kept() {
    for (size_t i = 0; i < slots.size(); ++i) {
        size_t index = first_on_page() + i;
        bool filled = index < kept.size(), is_chosen = filled && index == chosen;
        show_item(slots[i].view, filled ? kept[index].item.get() : nullptr, true);
        widgets.set_edge(slots[i].button, is_chosen ? 2.0f : 1.0f, is_chosen ? chosen_edge : slot_edge);
    }
    size_t page_count = (kept.size() + per_page - 1) / per_page;
    widgets.set_visible(pages, page_count > 1);
    widgets.set_text(page_text, std::to_string(chosen / per_page + 1) + " / " + std::to_string(page_count));

    const Item* item = kept.empty() ? nullptr : kept[chosen].item.get();
    show_item(large_view, item, false);
    // Only this one turns: each that does is drawn every frame.
    widgets.set_model_spin(large_view.model, item ? spin : 0.0f);
    widgets.set_text(chosen_name, item ? item->name : "");
    widgets.set_text(chosen_words, item ? item->description : "");
    widgets.set_text(message, item ? "" : "YOU HAVE NOTHING WITH YOU");
}

void Inventory::choose(size_t index) {
    if (index >= kept.size() || index == chosen) return;
    chosen = index;
    show_kept();
}

void Inventory::turn_page(int by) {
    if (screen != Screen::Kept || kept.empty()) return;
    if (by < 0 && first_on_page() > 0) choose(first_on_page() - per_page);
    if (by > 0) choose(first_on_page() + per_page);
}

void Inventory::choose_with_keys() {
    if (kept.empty()) return;
    nos::Vec3 step;
    for (const std::string& key : input.keys_just_pressed()) {
        if (key == "Left") step.x -= 1.0f;
        else if (key == "Right") step.x += 1.0f;
        else if (key == "Up") step.y += 1.0f;
        else if (key == "Down") step.y -= 1.0f;
        else if (auto walk = input.binding_value("Player", "Move", key)) step += *walk;
    }
    size_t last = kept.size() - 1;
    if (step.x > 0.5f) choose(std::min(chosen + 1, last));
    else if (step.x < -0.5f && chosen > 0) choose(chosen - 1);
    else if (step.y > 0.5f && chosen >= columns) choose(chosen - columns);
    // Down to the last one where the row below is shorter.
    else if (step.y < -0.5f && chosen / columns < last / columns) choose(std::min(chosen + columns, last));
}

void Inventory::look_at_chosen() {
    if (chosen < kept.size()) look_at(kept[chosen].object, kept[chosen].item, true);
}

void Inventory::put_down_chosen() {
    if (chosen >= kept.size()) return;
    const Thing thing = kept[chosen];
    nos::Entity player = world.player_pawn();
    auto view = placing::view_line(camera, transform, player);
    auto place = placing::in_front(physics, view, player, thing.lying, thing.object, put_down_lift);
    auto at = transform.get_of(thing.object);
    if (!place || !at) {
        widgets.set_text(message, "NO ROOM TO PUT IT DOWN HERE");
        return;
    }
    at->translation = place->at;
    at->rotation = thing.lying.rotation;
    transform.set_of(thing.object, *at);
    physics.set_collision_enabled(thing.object, true);
    rendering.set_visible(thing.object, true);
    // Nothing under it: it falls from there.
    if (thing.simulated || !place->stands) physics.set_simulating(thing.object, true);
    sound.play_with(nos::SoundSource::once(put_down_sound), nos::SoundPlace::at(place->at));
    kept.erase(kept.begin() + static_cast<std::ptrdiff_t>(chosen));
    if (chosen >= kept.size() && chosen > 0) --chosen;
    remember_carried();
    show(Screen::None);
}
