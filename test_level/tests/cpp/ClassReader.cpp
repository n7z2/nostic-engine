// Classes only for tests/classes.rs, not the Apartment's: one object reading another's
// class with components.get. Labelled (a class built on Label, which no level object
// has by itself) has a field, a value it works out as play starts and a function that
// asks the engine. ClassReader, on an object of its own, tags itself at its first
// on_tick:
// - "Read <words> <letters>" from the object `of`, as a Labelled;
// - "AsLabel" if it's the same object as the class it's built on;
// - "NotReader" if it isn't a ClassReader, "NoClass" if `plain`, an object without a
//   class, is nothing, "Gone" if no object is;
// - "Foreign" if `foreign`, whose class is of another library, is nothing;
// - "NoEngine" if the function that asks the engine throws, called from here.
#include <stdexcept>

#include <nos/actor.hpp>

class Label : public nos::Actor {
public:
    std::string words;
    size_t letters = 0;
};

class Labelled : public Label {
public:
    static constexpr bool ticks = false;
    static void fields(nos::Fields<Labelled>& f) { f.add("words", &Labelled::words); }
    void on_begin() override { letters = words.size(); }
    nos::Vec3 place() const { return transform.location(); }
};

class ClassReader : public nos::Actor {
public:
    nos::Entity of;
    nos::Entity plain;
    nos::Entity foreign;

    static void fields(nos::Fields<ClassReader>& f) {
        f.add("of", &ClassReader::of);
        f.add("plain", &ClassReader::plain);
        f.add("foreign", &ClassReader::foreign);
    }

    void on_tick(float) override {
        // Once the others have begun.
        if (++frames != 2) return;
        const Labelled* labelled = components.get<Labelled>(of);
        if (!labelled) return;
        tags.add(self, "Read " + labelled->words + " " + std::to_string(labelled->letters));
        if (components.get<Label>(of) == labelled) tags.add(self, "AsLabel");
        if (!components.get<ClassReader>(of) && components.get<ClassReader>(self) == this) tags.add(self, "NotReader");
        if (plain && !components.get<nos::Actor>(plain)) tags.add(self, "NoClass");
        if (!components.get<nos::Actor>(nos::Entity())) tags.add(self, "Gone");
        if (foreign && !components.get<nos::Actor>(foreign)) tags.add(self, "Foreign");
        try {
            labelled->place();
        } catch (const std::logic_error&) {
            tags.add(self, "NoEngine");
        }
    }

private:
    int frames = 0;
};

extern "C" const NosClass* const* class_reader_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(Labelled), NOS_CLASS(ClassReader)};
    *count = 2;
    return list;
}
