// A class only for tests/classes.rs, not one of the Apartment's: it tells one of its
// object's components events, as another class would tell the Apartment's
// OpenClose or MoveBetweenPoints: names[0] as it begins, then the next one every
// `every` seconds. It tags itself "Sent" once it has sent them all, and "NoComponent"
// if its object has no component called `component`.
#include <nos/actor.hpp>

#include <string>
#include <vector>

class EventSender : public nos::Actor {
public:
    static constexpr bool ticks = false;

    std::string component;
    std::vector<std::string> names;
    float every = 1.0f;

    static void fields(nos::Fields<EventSender>& f) {
        f.add("component", &EventSender::component);
        f.add("names", &EventSender::names);
        f.add("every", &EventSender::every);
    }

    void on_begin() override {
        to = components.find(self, component);
        if (!to) {
            tags.add(self, "NoComponent");
            return;
        }
        send_next();
    }

private:
    nos::Entity to;
    size_t next = 0;

    void send_next() {
        if (next >= names.size()) {
            tags.add(self, "Sent");
            return;
        }
        events.send(to, names[next++]);
        timers.after(every, [this] { send_next(); });
    }
};

extern "C" const NosClass* const* event_sender_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(EventSender)};
    *count = 1;
    return list;
}
