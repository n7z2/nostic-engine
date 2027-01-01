#include "Notice.h"

void Notice::on_begin() {
    const nos::Colour red{0.55f, 0.05f, 0.05f};
    nos::Entity root = widgets.create_on_panel(self);
    if (!root) {
        log.warning("Notice: put it on a Panel");
        return;
    }
    // Its own words, or its row's of the table (the log says why if it isn't there).
    const NoticeText* from_table = table.empty() ? nullptr : tables.row<NoticeText>(table, row);
    NoticeText own;
    own.title = title;
    own.lines = lines;
    own.signed_by = signed_by;
    const NoticeText& words = from_table ? *from_table : own;
    // The paper, filling the panel.
    nos::Entity paper = widgets.add(root, nos::WidgetType::Box, "Paper");
    widgets.set_anchor(paper, nos::Anchor::Stretch);
    widgets.set_padding(paper, 10.0f, 12.0f, 10.0f, 10.0f);
    widgets.set_colour(paper, {0.86f, 0.83f, 0.72f});
    widgets.set_edge(paper, 2.0f, {0.55f, 0.5f, 0.4f});
    nos::Entity column = widgets.add(paper, nos::WidgetType::Column, "Lines");
    widgets.set_alignment(column, nos::Align::Fill, nos::Align::Fill);
    widgets.set_gap(column, 0.0f, 8.0f);

    nos::Entity heading = widgets.add(column, nos::WidgetType::Text, "Title");
    widgets.set_alignment(heading, nos::Align::Centre, nos::Align::Start);
    widgets.set_font(heading, "", 26.0f);
    widgets.set_colour(heading, red);
    widgets.set_text(heading, words.title);
    nos::Entity rule = widgets.add(column, nos::WidgetType::Box, "Rule");
    widgets.set_alignment(rule, nos::Align::Fill, nos::Align::Start);
    widgets.set_size(rule, 0.0f, 2.0f);
    widgets.set_colour(rule, red);

    // Its lines, one under the other.
    std::string text;
    for (size_t i = 0; i < words.lines.size(); ++i) text += (i ? "\n" : "") + words.lines[i];
    nos::Entity body = widgets.add(column, nos::WidgetType::Text, "Body");
    widgets.set_font(body, "", 13.0f);
    widgets.set_colour(body, {0.1f, 0.1f, 0.12f});
    widgets.set_text(body, text);
    // The rest of the room, so the signature is at the bottom.
    nos::Entity space = widgets.add(column, nos::WidgetType::Spacer, "Space");
    widgets.set_alignment(space, nos::Align::Start, nos::Align::Fill);
    nos::Entity signature = widgets.add(column, nos::WidgetType::Text, "Signed");
    widgets.set_alignment(signature, nos::Align::End, nos::Align::Start);
    widgets.set_font(signature, "", 11.0f);
    widgets.set_colour(signature, {0.25f, 0.25f, 0.3f});
    widgets.set_text(signature, words.signed_by);
}
