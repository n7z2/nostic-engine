// A class only for tests/classes.rs, not one of the Apartment's: when it begins
// it makes a widget over the player's view from code, element by element, and
// tags itself with what the engine gave back:
// - "Made" if every element came back, "TextHoldsNothing" if adding into a text
//   gave none, "Found" if widgets.find(root, "OkLabel") is the label;
// - each click of the "Ok" button tags it "Clicked<n>" and writes "Clicked <n>"
//   in the title; the second click removes the menu with the button in it;
// - the "Mute" button's function is taken off again with an empty one, so its
//   clicks tag nothing ("Muted" would say otherwise).
#include <string>

#include <nos/actor.hpp>

class Hud : public nos::Actor {
public:
    static constexpr bool ticks = false;

    void on_begin() override {
        root = widgets.create_on_screen(2);
        title = widgets.add(root, nos::WidgetType::Text, "Title");
        widgets.set_text(title, "Hello");
        widgets.set_anchor(title, nos::Anchor::Top);
        widgets.set_position(title, 0.0f, 20.0f);
        widgets.set_font(title, "", 24.0f);
        widgets.set_colour(title, {1.0f, 0.2f, 0.2f});
        widgets.set_shadow(title, 1.0f, 1.0f);
        widgets.set_text_alignment(title, nos::Align::End);

        menu = widgets.add(root, nos::WidgetType::Column, "Menu");
        widgets.set_anchor(menu, nos::Anchor::Centre);
        widgets.set_gap(menu, 0.0f, 6.0f);
        nos::Entity ok = widgets.add(menu, nos::WidgetType::Button, "Ok");
        widgets.set_padding(ok, 8.0f, 4.0f, 8.0f, 4.0f);
        widgets.set_alignment(ok, nos::Align::Centre, nos::Align::Start);
        nos::Entity label = widgets.add(ok, nos::WidgetType::Text, "OkLabel");
        widgets.set_text(label, "OK");
        nos::Entity bar = widgets.add(menu, nos::WidgetType::ProgressBar, "Bar");
        widgets.set_size(bar, 100.0f, 8.0f);
        widgets.set_progress(bar, 0.5f);
        nos::Entity grid = widgets.add(menu, nos::WidgetType::Grid, "Keys");
        widgets.set_columns(grid, 3);
        nos::Entity dot = widgets.add(root, nos::WidgetType::Image, "Dot");
        widgets.set_image(dot, "");
        widgets.set_visible(dot, false);

        if (title && menu && ok && label && bar && grid && dot) tags.add(self, "Made");
        if (!widgets.add(title, nos::WidgetType::Text, "Inside")) tags.add(self, "TextHoldsNothing");
        if (widgets.find(root, "OkLabel") == label) tags.add(self, "Found");

        widgets.on_clicked(ok, [this] {
            clicks += 1;
            tags.add(self, "Clicked" + std::to_string(clicks));
            widgets.set_text(title, "Clicked " + std::to_string(clicks));
            if (clicks == 2) widgets.remove(menu);
        });

        nos::Entity mute = widgets.add(root, nos::WidgetType::Button, "Mute");
        widgets.on_clicked(mute, [this] { tags.add(self, "Muted"); });
        widgets.on_clicked(mute, {});
    }

private:
    nos::Entity root;
    nos::Entity title;
    nos::Entity menu;
    int clicks = 0;
};

extern "C" const NosClass* const* hud_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(Hud)};
    *count = 1;
    return list;
}
