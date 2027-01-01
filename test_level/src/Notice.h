#pragma once
#include <nos/actor.hpp>

/// A notice's words, as a row of a data table of them (assets/Data/Notices.table.ron,
/// made from Notices.csv beside it): a Notice given one of its rows shows them.
struct NoticeText : nos::GameData {
    /// In red, over a line.
    std::string title = "NOTICE";
    /// A row each; an empty one for a gap (in the spreadsheet, a line each in the cell).
    std::vector<std::string> lines;
    /// At the bottom right.
    std::string signed_by;

    static void fields(nos::Fields<NoticeText>& f) {
        f.add("title", &NoticeText::title);
        f.add("lines", &NoticeText::lines);
        f.add("signed_by", &NoticeText::signed_by);
    }
};

/// A paper notice, on a Panel placed in the level (Add > Things > Panel, glow
/// off so the room lights it): makes its own widget on the panel from code, a
/// `title` in red over a line, its `lines` (an array: a row each in Details, an
/// empty one for a gap) and who `signed` it at the bottom right; or those of its
/// row of a table of notices' words (`words`). Sizes are in the panel's own pixels
/// (240 lines high in the Apartment).
class Notice : public nos::Actor {
public:
    /// A row of a data table of notices' words (NoticeText rows), shown instead of
    /// the title, lines and signature below.
    nos::RowRef<NoticeText> words;
    /// In red, over a line.
    std::string title = "NOTICE";
    /// A row each; an empty one for a gap.
    std::vector<std::string> lines;
    /// At the bottom right.
    std::string signed_by;

    static void fields(nos::Fields<Notice>& f) {
        f.add("words", &Notice::words);
        f.add("title", &Notice::title);
        f.add("lines", &Notice::lines);
        f.add("signed_by", &Notice::signed_by);
    }

    void on_begin() override;
};
