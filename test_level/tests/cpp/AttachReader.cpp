// A class only for tests/classes.rs, not one of the Apartment's: what's attached in
// the level, read and let go of from C++. Its fields name a shelf and a book the level
// attaches to it. It tags itself with what went right:
// - as it begins: "Seen" if the book's attach parent is the shelf and the shelf has
//   only the book attached; lets go of the book; "LetGo" if it isn't attached any more,
//   and still where it was (its location then in the level, not from the shelf);
// - at 0.2 s: "StaysLetGo" if it still isn't (the level doesn't attach it again until
//   Stop).
#include <nos/actor.hpp>

class AttachReader : public nos::Actor {
public:
    nos::Entity shelf;
    nos::Entity book;

    static void fields(nos::Fields<AttachReader>& f) {
        f.add("shelf", &AttachReader::shelf);
        f.add("book", &AttachReader::book);
    }

    void on_begin() override {
        tag_if(transform.attach_parent(book) == shelf && transform.attached_to(shelf) == std::vector<nos::Entity>{book}, "Seen");
        // Attached, its location is from the shelf (which isn't turned); let go of, in the level.
        std::optional<nos::Vec3> was = transform.location_of(book);
        std::optional<nos::Vec3> shelf_at = transform.location_of(shelf);
        transform.detach(book);
        std::optional<nos::Vec3> now = transform.location_of(book);
        bool kept = was && shelf_at && now && (*now - (*shelf_at + *was)).length() < 0.001f;
        tag_if(!transform.attach_parent(book) && kept, "LetGo");
        timers.after(0.2f, [this] { tag_if(!transform.attach_parent(book), "StaysLetGo"); });
    }

private:
    void tag_if(bool right, const char* tag) {
        if (right) tags.add(self, tag);
    }
};

extern "C" const NosClass* const* attach_reader_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(AttachReader)};
    *count = 1;
    return list;
}
