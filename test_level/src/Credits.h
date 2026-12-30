#pragma once
#include <nos/actor.hpp>

#include <string>
#include <vector>

/// The game's credits, shown page by page over a black screen once it's sent
/// "open": a first page with `title` and `opening_lines`, then what every
/// CREDITS.md in assets/ says (each folder of downloaded assets has one, saying
/// where they came from and their licence), read from the files as it opens, so a
/// line added to one is shown without building anything. Each page fades in,
/// stays `page_seconds` and fades out; `next_keys` go on to the next page at once,
/// `skip_keys` end the credits. As they end it tells the object that opened them
/// "credits_closed" (a menu shows again, the Ending goes on to its next level).
///
/// What it shows of a CREDITS.md: a heading (`# Sounds`) starts a page of its own
/// (none: the file's folder's name), each row of a table is a credit, its first
/// cell above the others, a line each (the table's first row, its header, is left
/// out), and a paragraph is a line of its own; links show their words, and what's
/// between <!-- and --> isn't shown (notes for whoever adds a line).
///
/// Written from general engine functions (files.find and files.load_text, widgets,
/// input.keys_just_pressed, events): the engine has no credits of its own. Unreal:
/// a credits widget filled from a data table or text file the game reads.
class Credits : public nos::Actor {
public:
    /// It shows while the game is paused too (the Ending pauses it).
    static constexpr bool ticks_when_paused = true;

    /// The first page's heading.
    std::string title = "CREDITS";
    /// The first page's lines under it: who made the game.
    std::vector<std::string> opening_lines;
    /// The most credits a page shows.
    int credits_per_page = 6;
    /// Seconds each page stays.
    float page_seconds = 6.0f;
    /// Seconds a page takes to fade in, and to fade out.
    float fade_seconds = 0.5f;
    /// Keys that go on to the next page at once.
    std::vector<std::string> next_keys = {"Enter", "Space"};
    /// Keys that end the credits at once.
    std::vector<std::string> skip_keys = {"Escape"};

    static void fields(nos::Fields<Credits>& f) {
        f.add("title", &Credits::title);
        f.add("opening_lines", &Credits::opening_lines);
        f.add("credits_per_page", &Credits::credits_per_page).clamp_min(1);
        f.add("page_seconds", &Credits::page_seconds).units(nos::Unit::Seconds).clamp_min(0);
        f.add("fade_seconds", &Credits::fade_seconds).units(nos::Unit::Seconds).clamp_min(0);
        f.add("next_keys", &Credits::next_keys);
        f.add("skip_keys", &Credits::skip_keys);
    }

    static void answers(nos::EventList& e) {
        e.add("open", "Shows the credits from their first page; the sender is told credits_closed as they end");
        e.add("close", "Ends the credits at once");
    }

    void on_begin() override;
    void on_tick(float dt) override;
    void on_event(const std::string& name, nos::Entity from) override;

    /// One credit: what it's for, and who made it and where it's from, under it.
    struct Credit {
        std::string what;
        std::string from;
    };
    /// A page's heading and its credits.
    struct Page {
        std::string heading;
        std::vector<Credit> credits;
    };

private:
    /// The pages of what the CREDITS files say now.
    std::vector<Page> read_pages();
    void open();
    void show_page();
    void close();

    nos::Entity root;
    /// The black screen, the pages on it.
    nos::Entity back;
    /// The page shown, faded in and out.
    nos::Entity shown;
    std::vector<Page> pages;
    size_t page = 0;
    /// Seconds since the page began showing, or began fading out.
    float time = 0.0f;
    bool is_open = false;
    bool leaving = false;
    /// Its first frame: the key or click that opened it has had its say.
    bool first_frame = false;
    /// Who's told credits_closed.
    nos::Entity opener;
};
