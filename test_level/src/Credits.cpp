#include "Credits.h"

#include <algorithm>

namespace {
const nos::Colour bone{0.92f, 0.92f, 0.88f};
const nos::Colour faded{0.55f, 0.55f, 0.52f};
/// Rule 7's name for a folder's credits.
const char* const credits_file = "CREDITS.md";

std::string trimmed(const std::string& text) {
    size_t start = text.find_first_not_of(" \t\r");
    if (start == std::string::npos) return "";
    size_t end = text.find_last_not_of(" \t\r");
    return text.substr(start, end - start + 1);
}

/// Markdown's marks taken off: a link's words without where it goes, no ** or `.
std::string plain(const std::string& text) {
    std::string out;
    for (size_t i = 0; i < text.size(); ++i) {
        char c = text[i];
        if (c == '[') {
            size_t close = text.find("](", i);
            size_t end = close == std::string::npos ? close : text.find(')', close);
            if (end != std::string::npos) {
                out += text.substr(i + 1, close - i - 1);
                i = end;
                continue;
            }
        }
        if (c == '`' || (c == '*' && i + 1 < text.size() && text[i + 1] == '*')) {
            if (c == '*') ++i;
            continue;
        }
        out += c;
    }
    return trimmed(out);
}

/// The text without what's between <!-- and -->.
std::string without_comments(const std::string& text) {
    std::string out;
    size_t at = 0;
    while (true) {
        size_t start = text.find("<!--", at);
        out += text.substr(at, start == std::string::npos ? std::string::npos : start - at);
        if (start == std::string::npos) break;
        size_t end = text.find("-->", start + 4);
        if (end == std::string::npos) break;
        at = end + 3;
    }
    return out;
}

/// A table row's cells, the outer bars left out.
std::vector<std::string> cells(const std::string& row) {
    std::vector<std::string> found;
    std::string inner = trimmed(row);
    if (!inner.empty() && inner.front() == '|') inner.erase(0, 1);
    if (!inner.empty() && inner.back() == '|') inner.pop_back();
    size_t at = 0;
    while (true) {
        size_t bar = inner.find('|', at);
        found.push_back(plain(inner.substr(at, bar == std::string::npos ? std::string::npos : bar - at)));
        if (bar == std::string::npos) break;
        at = bar + 1;
    }
    return found;
}

/// The row under a table's header: only -, : and spaces in its cells.
bool is_rule(const std::string& row) {
    std::string inner = trimmed(row);
    return inner.find('-') != std::string::npos && inner.find_first_not_of("|-: ") == std::string::npos;
}

/// A table's rows as credits: the first cell what it is, the others under it, a line each.
void add_table(const std::vector<std::string>& rows, std::vector<Credits::Credit>& to) {
    // A header and the rule under it are left out.
    size_t first = rows.size() >= 2 && is_rule(rows[1]) ? 2 : 0;
    for (size_t i = first; i < rows.size(); ++i) {
        if (is_rule(rows[i])) continue;
        std::vector<std::string> row = cells(rows[i]);
        Credits::Credit credit{row.empty() ? "" : row[0], ""};
        for (size_t c = 1; c < row.size(); ++c) {
            if (row[c].empty()) continue;
            if (!credit.from.empty()) credit.from += "\n";
            credit.from += row[c];
        }
        if (!credit.what.empty() || !credit.from.empty()) to.push_back(credit);
    }
}

/// The folder a file is in, by its last part ("Sounds/CREDITS.md": "Sounds").
std::string folder_of(const std::string& path) {
    size_t slash = path.rfind('/');
    if (slash == std::string::npos) return "";
    std::string folder = path.substr(0, slash);
    size_t before = folder.rfind('/');
    return before == std::string::npos ? folder : folder.substr(before + 1);
}

/// What a CREDITS file says, as its headings' parts: a heading and the credits under it.
std::vector<Credits::Page> parts_of(const std::string& path, const std::string& text) {
    std::vector<Credits::Page> parts{{folder_of(path), {}}};
    std::vector<std::string> table;
    std::string paragraph;
    auto end_block = [&] {
        if (!table.empty()) add_table(table, parts.back().credits);
        if (!paragraph.empty()) parts.back().credits.push_back({"", plain(paragraph)});
        table.clear();
        paragraph.clear();
    };
    std::string all = without_comments(text);
    size_t at = 0;
    while (at <= all.size()) {
        size_t end = all.find('\n', at);
        if (end == std::string::npos) end = all.size();
        std::string line = trimmed(all.substr(at, end - at));
        at = end + 1;
        if (line.empty()) {
            end_block();
        } else if (line.front() == '#') {
            end_block();
            size_t words = line.find_first_not_of('#');
            std::string heading = words == std::string::npos ? "" : plain(line.substr(words));
            // The file's first heading names the part before it, if nothing's in it yet.
            if (parts.back().credits.empty()) parts.back().heading = heading;
            else parts.push_back({heading, {}});
        } else if (line.front() == '|') {
            if (!paragraph.empty()) end_block();
            table.push_back(line);
        } else {
            if (!table.empty()) end_block();
            paragraph += paragraph.empty() ? line : " " + line;
        }
    }
    end_block();
    parts.erase(std::remove_if(parts.begin(), parts.end(), [](const Credits::Page& p) { return p.credits.empty(); }), parts.end());
    return parts;
}

bool any_pressed(const std::vector<std::string>& pressed, const std::vector<std::string>& keys) {
    return std::any_of(keys.begin(), keys.end(), [&](const std::string& key) {
        return std::find(pressed.begin(), pressed.end(), key) != pressed.end();
    });
}
}  // namespace

void Credits::on_begin() {
    is_open = false;
}

std::vector<Credits::Page> Credits::read_pages() {
    std::vector<Page> read;
    Page first{title, {}};
    for (const std::string& line : opening_lines) first.credits.push_back({line, ""});
    read.push_back(first);
    size_t per_page = static_cast<size_t>(std::max(1, credits_per_page));
    for (const std::string& path : files.find("", credits_file, true)) {
        std::optional<std::string> text = files.load_text(path);
        if (!text) {
            log.warning("Credits: couldn't read " + path);
            continue;
        }
        for (const Page& part : parts_of(path, *text)) {
            // A long part goes on over pages, under the same heading.
            for (size_t i = 0; i < part.credits.size(); i += per_page) {
                size_t end = std::min(part.credits.size(), i + per_page);
                read.push_back({part.heading, std::vector<Credit>(part.credits.begin() + i, part.credits.begin() + end)});
            }
        }
    }
    return read;
}

void Credits::open() {
    if (root) widgets.remove(root);
    pages = read_pages();
    page = 0;
    is_open = true;
    first_frame = true;
    // Over the game's screens and menus, under the loading screen.
    root = widgets.create_on_screen(60);
    back = widgets.add(root, nos::WidgetType::Box, "Credits Screen");
    widgets.set_anchor(back, nos::Anchor::Stretch);
    widgets.set_colour(back, {0.0f, 0.0f, 0.0f, 1.0f});
    show_page();
}

void Credits::show_page() {
    if (shown) widgets.remove(shown);
    time = 0.0f;
    leaving = false;
    const Page& now = pages[page];
    shown = widgets.add(back, nos::WidgetType::Column, "Credits Page");
    widgets.set_alignment(shown, nos::Align::Centre, nos::Align::Centre);
    widgets.set_gap(shown, 0.0f, 10.0f);
    nos::Entity heading = widgets.add(shown, nos::WidgetType::Text, "Credits Heading");
    widgets.set_font(heading, "", 24.0f);
    widgets.set_colour(heading, bone);
    widgets.set_shadow(heading, 2.0f, 2.0f);
    widgets.set_alignment(heading, nos::Align::Centre, nos::Align::Start);
    widgets.set_text(heading, now.heading);
    nos::Entity gap = widgets.add(shown, nos::WidgetType::Spacer, "Credits Gap");
    widgets.set_size(gap, 0.0f, 8.0f);
    for (const Credit& credit : now.credits) {
        nos::Entity one = widgets.add(shown, nos::WidgetType::Column, "Credit");
        widgets.set_alignment(one, nos::Align::Centre, nos::Align::Start);
        widgets.set_gap(one, 0.0f, 2.0f);
        if (!credit.what.empty()) {
            nos::Entity what = widgets.add(one, nos::WidgetType::Text, "Credit What");
            widgets.set_font(what, "", 16.0f);
            widgets.set_colour(what, bone);
            widgets.set_alignment(what, nos::Align::Centre, nos::Align::Start);
            widgets.set_text(what, credit.what);
        }
        if (!credit.from.empty()) {
            nos::Entity from = widgets.add(one, nos::WidgetType::Text, "Credit From");
            widgets.set_font(from, "", 12.0f);
            widgets.set_colour(from, faded);
            widgets.set_alignment(from, nos::Align::Centre, nos::Align::Start);
            // Long ones wrap, each line centred.
            widgets.set_size(from, 640.0f, 0.0f);
            widgets.set_text_alignment(from, nos::Align::Centre);
            widgets.set_text(from, credit.from);
        }
    }
    widgets.play_fade(shown, 0.0f, 1.0f, fade_seconds);
}

void Credits::close() {
    if (!is_open) return;
    is_open = false;
    if (root) widgets.remove(root);
    root = back = shown = nos::Entity();
    pages.clear();
    if (opener) events.send(opener, "credits_closed");
}

void Credits::on_tick(float dt) {
    if (!is_open) return;
    if (first_frame) {
        first_frame = false;
    } else {
        std::vector<std::string> pressed = input.keys_just_pressed();
        if (any_pressed(pressed, skip_keys)) {
            close();
            return;
        }
        if (!leaving && any_pressed(pressed, next_keys)) {
            leaving = true;
            time = 0.0f;
            widgets.play_fade(shown, 1.0f, 0.0f, fade_seconds);
        }
    }
    time += dt;
    if (!leaving && time >= fade_seconds + page_seconds) {
        leaving = true;
        time = 0.0f;
        widgets.play_fade(shown, 1.0f, 0.0f, fade_seconds);
    } else if (leaving && time >= fade_seconds) {
        if (++page >= pages.size()) close();
        else show_page();
    }
}

void Credits::on_event(const std::string& name, nos::Entity from) {
    if (name == "open") {
        opener = from;
        open();
    } else if (name == "close") {
        close();
    }
}
