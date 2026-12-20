// A class only for tests/classes.rs, not one of the Apartment's: when it begins
// it shows the model of a data file of the game's own kind (src/Item.h) in a
// widget, with every function for one, and tags itself with what they say:
// - "Turn 30 60 -170" (asked for 80 of pitch, past its limit, and 190 of roll),
//   then "Added -170 50 -170" once 160 of yaw and -10 of pitch are added;
// - "Zoom 2" (asked for 5) and "NoModel" if a text has neither turn nor zoom.
// A second one spins and is asked for a clip it doesn't have.
#include <cmath>
#include <string>

#include "../../src/Item.h"

class ModelProbe : public nos::Actor {
public:
    static constexpr bool ticks = false;

    void on_begin() override {
        nos::DataRef<Item> item = data.get<Item>("Video Tape");
        if (!item) return;
        nos::Entity root = widgets.create_on_screen(1);
        nos::Entity shown = widgets.add(root, nos::WidgetType::Model, "Shown");
        widgets.set_anchor(shown, nos::Anchor::Centre);
        widgets.set_size(shown, 200.0f, 160.0f);
        widgets.set_colour(shown, {0.0f, 0.0f, 0.0f, 0.5f});
        widgets.set_model(shown, item->model);
        widgets.set_model_limits(shown, -45.0f, 60.0f, 0.5f, 2.0f);
        widgets.set_model_turn(shown, 30.0f, 80.0f, 190.0f);
        tags.add(self, "Turn " + said(widgets.model_turn(shown)));
        widgets.turn_model(shown, 160.0f, -10.0f);
        tags.add(self, "Added " + said(widgets.model_turn(shown)));
        widgets.set_model_zoom(shown, 5.0f);
        tags.add(self, "Zoom " + std::to_string(std::lround(widgets.model_zoom(shown))));
        widgets.set_model_view(shown, 10.0f, 20.0f, 40.0f);
        widgets.set_model_light(shown, {0.0f, -1.0f, 0.0f}, {1.0f, 0.5f, 0.25f}, 0.75f, 0.125f);
        widgets.set_model_mouse(shown, 1.0f, 0.5f);

        nos::Entity small = widgets.add(root, nos::WidgetType::Model, "Small");
        widgets.set_model(small, item->model);
        widgets.set_model_animation(small, "Open");
        widgets.set_model_spin(small, 90.0f);

        nos::Entity text = widgets.add(root, nos::WidgetType::Text, "Text");
        widgets.set_model_zoom(text, 2.0f);
        if (widgets.model_zoom(text) == 0.0f && said(widgets.model_turn(text)) == "0 0 0") tags.add(self, "NoModel");
    }

private:
    static std::string said(nos::Vec3 turn) {
        return std::to_string(std::lround(turn.x)) + " " + std::to_string(std::lround(turn.y)) + " " + std::to_string(std::lround(turn.z));
    }
};

extern "C" const NosClass* const* model_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(ModelProbe), NOS_DATA(Item)};
    *count = 2;
    return list;
}
