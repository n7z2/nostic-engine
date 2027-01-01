// Only for tests/classes.rs, not the Apartment's: kinds of data (nos::GameData)
// and a class that reads them: by its fields, by name, and all of a kind, and rows of
// a data table of them, also chosen in fields (nos::RowRef). As it begins, and a frame
// later, it tags itself with what it read.
#include <nos/actor.hpp>

struct Lock;

struct Key : nos::GameData {
    /// As the player reads it.
    std::string title = "Key";
    float weight = 0.5f;
    int teeth = 4;
    bool brass = false;
    std::string picture;
    std::vector<std::string> notes;
    std::vector<float> cuts = {1.0f};
    nos::DataRef<Lock> opens;
    std::vector<nos::DataRef<Key>> ring;
    /// A row of a table of keys (a table's row may name another's).
    nos::RowRef<Key> next;

    static void fields(nos::Fields<Key>& f) {
        f.add("title", &Key::title);
        f.add("weight", &Key::weight).units(nos::Unit::Kilograms).clamp_min(0);
        f.add("teeth", &Key::teeth);
        f.add("brass", &Key::brass);
        f.add("picture", &Key::picture).asset(nos::AssetKind::Texture);
        f.add("notes", &Key::notes);
        f.add("cuts", &Key::cuts);
        f.add("opens", &Key::opens);
        f.add("ring", &Key::ring);
        f.add("next", &Key::next);
    }
};

struct Lock : nos::GameData {
    std::string room;
    nos::DataRef<Key> key;

    static void fields(nos::Fields<Lock>& f) {
        f.add("room", &Lock::room);
        f.add("key", &Lock::key);
    }
};

// Not listed below: asking for one is an error in the log, not a crash.
struct Unlisted : nos::GameData {
    static void fields(nos::Fields<Unlisted>&) {}
};

// What DataProbe has from a class it's built on.
class HasKeys : public nos::Actor {
public:
    nos::DataRef<Key> item;
    std::vector<nos::DataRef<Key>> spares;
};

class DataProbe : public HasKeys {
public:
    static constexpr bool ticks = false;
    nos::DataRef<Key> usual{"Keys/Master.data.ron"};
    std::string look_up;
    std::string table;
    nos::RowRef<Key> pick;
    std::vector<nos::RowRef<Key>> picks;
    nos::RowRef<Lock> wrong_pick;
    nos::RowRef<> any_pick;

    static void fields(nos::Fields<DataProbe>& f) {
        f.add("item", &DataProbe::item);
        f.add("spares", &DataProbe::spares);
        f.add("usual", &DataProbe::usual).tooltip("Where none is chosen.");
        f.add("look_up", &DataProbe::look_up);
        f.add("table", &DataProbe::table).asset(nos::AssetKind::DataTable);
        f.add("pick", &DataProbe::pick);
        f.add("picks", &DataProbe::picks);
        f.add("wrong_pick", &DataProbe::wrong_pick);
        f.add("any_pick", &DataProbe::any_pick);
    }

    void on_begin() override {
        kept_ = item.get();
        read();
        for (const char* event : {"read none", "unlisted", "again"}) events.send(self, event);
        // The test changes the file meanwhile: the same pointer has its new values. And
        // the table: the row kept has its new values too, the rows are the new ones.
        kept_row_ = table.empty() ? nullptr : tables.row<Key>(table, "Brass");
        timers.after(0.3f, [this] {
            if (kept_row_) {
                std::string rows;
                for (const auto& name : tables.row_names(table)) rows += name + ";";
                tags.add(self, "LaterRow=" + kept_row_->title + " " + std::to_string(kept_row_->teeth) + " rows " + rows);
            }
            tags.add(self, "Later=" + kept_->title + " " + said(item));
        });
    }
    void on_event(const std::string& name, nos::Entity) override {
        // Each throws, which ends the event with a line in the log.
        if (name == "read none") {
            nos::DataRef<Key> none;
            tags.add(self, "Read " + none->title);
        }
        if (name == "unlisted") {
            data.all<Unlisted>();
            tags.add(self, "Listed");
        }
        if (name == "again") {
            tags.add(self, item.get() == kept_ ? "Same" : "Moved");
            read();
        }
    }
    // Still there to be read.
    void on_end() override { log.info("ended with " + said(item)); }

private:
    const Key* kept_ = nullptr;
    const Key* kept_row_ = nullptr;

    void read() {
        tags.add(self, "Item=" + said(item));
        tags.add(self, "Usual=" + said(usual));
        for (size_t n = 0; n < spares.size(); ++n) tags.add(self, "Spare" + std::to_string(n) + "=" + said(spares[n]));
        std::string all;
        for (const auto& key : data.all<Key>()) all += key.name() + (key ? " " : "! ");
        tags.add(self, "All=" + all);
        if (!look_up.empty()) {
            auto found = data.get<Key>(look_up);
            tags.add(self, "Found=" + found.path());
            tags.add(self, data.get<Lock>(look_up) ? "A lock too" : "No lock");
            if (found && found->opens) tags.add(self, "Opens=" + found->opens->room + " with " + found->opens->key->title);
        }
        if (!table.empty()) {
            std::string rows;
            for (const auto& name : tables.row_names(table)) rows += name + ";";
            tags.add(self, "Rows=" + rows);
            // A row in any case, with the data asset it names; of a kind its rows aren't.
            if (const Key* brass = tables.row<Key>(table, "BRASS")) {
                tags.add(self, "Row=" + brass->title + " " + std::to_string(brass->teeth) + " opens " + (brass->opens ? brass->opens->room : "none"));
            }
            tags.add(self, std::string(tables.row<Lock>(table, "Brass") ? "A lock row" : "No lock row"));
            tags.add(self, std::string(tables.row<Key>(table, "Gold") ? "Gold" : "No gold"));
            tags.add(self, "Has=" + std::to_string(tables.has_row(table, "plain key")) + std::to_string(tables.has_row(table, "Gold")));
        }
        // Rows chosen in fields: the row, nullptr for one that isn't there, of another
        // kind, or none chosen; a row's own row field; one of any kind read by its kind.
        auto picked = [&](const nos::RowRef<Key>& at) {
            const Key* key = tables.row(at);
            return key ? key->title : std::string(at.is_none() ? "unset" : "none");
        };
        std::string picks_said = "Pick=" + picked(pick);
        for (const auto& each : picks) picks_said += " " + picked(each);
        picks_said += tables.row(wrong_pick) ? " lock" : " no lock";
        const Key* any = tables.row<Key>(any_pick.table, any_pick.row);
        picks_said += " any " + (any ? any->title : std::string("none"));
        if (const Key* picked_key = tables.row(pick)) {
            const Key* next_key = tables.row(picked_key->next);
            picks_said += " next " + (next_key ? next_key->title + " " + std::to_string(next_key->teeth) : std::string("none"));
        }
        tags.add(self, picks_said);
    }
    static std::string said(const nos::DataRef<Key>& key) {
        if (!key) return "none";
        std::string text = key->title + " " + std::to_string(static_cast<int>(key->weight * 100)) + "g " +
                           std::to_string(key->teeth) + (key->brass ? " brass" : "");
        for (const auto& note : key->notes) text += " " + note;
        text += " cuts" + std::to_string(key->cuts.size());
        for (const auto& other : key->ring) text += " +" + (other ? other->title : "none");
        return text;
    }
};

extern "C" const NosClass* const* data_probe_test_classes(uint32_t* count) {
    static const NosClass* const list[] = {NOS_CLASS(DataProbe), NOS_DATA(Key), NOS_DATA(Lock)};
    *count = 3;
    return list;
}

// What a kind of data and the values crossing the border are laid out as, for
// the test to compare with the engine's #[repr(C)] structs.
extern "C" uint32_t data_probe_layout(uint32_t* out) {
    const uint32_t layout[] = {
        sizeof(NosValue),
        offsetof(NosValue, count),
        offsetof(NosValue, entity),
        offsetof(NosValue, data),
        sizeof(NosClass),
        offsetof(NosClass, ticks_when_paused),
        offsetof(NosClass, data),
        offsetof(NosClass, base),
        offsetof(NosClass, on_hit),
    };
    const uint32_t count = sizeof(layout) / sizeof(layout[0]);
    for (uint32_t n = 0; n < count; ++n) out[n] = layout[n];
    return count;
}
