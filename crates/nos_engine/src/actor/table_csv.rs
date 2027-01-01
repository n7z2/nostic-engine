//! Data tables made from a spreadsheet's CSV, as Unreal imports one into a
//! `UDataTable` (`UDataTable::CreateTableFromCSVString`): the first line names the
//! columns, each line after it is a row, its first cell the row's name and the others
//! its fields, by the column's name.
//!
//! - A column is the field of that name, or of it in any case, or of the name the
//!   editor shows for it ("Signed By" for `signed_by`).
//! - A cell is read as the field's kind: a text as it is (empty is empty); a number
//!   (`2`, `0.5`), one the field can hold (not `-1` for an unsigned one, nor more than
//!   its size holds); a yes or no (`true` / `false`, also `yes` / `no`, `on` / `off`,
//!   `1` / `0`, any case); a list of texts one a line in the cell (a spreadsheet's line break inside a
//!   cell), or written as `ron` (`["a", "b"]`); a list of anything else separated by
//!   commas in the cell (`1, 2, 3`); anything else as `ron` writes it (`(1.0, 2.0, 0.0)`).
//!   An empty cell of a number, a yes or no or anything but a text or list leaves the
//!   kind's default.
//! - The text is CSV as spreadsheets save it: cells split at commas, a cell in
//!   double quotes may hold commas, line breaks and quotes written twice (`""`); a
//!   UTF-8 mark first (BOM) and Windows line ends are read too.
//!
//! What can't be read is said, line by line, and left out ([`DataTable::from_csv`]).

use std::collections::{BTreeMap, HashSet};

use ron::{Number, Value};

use super::{
    data::Make,
    tables::{row_key, wrong_row_name, DataTable, TableRow},
    DataKind, FieldKind, FieldList,
};

impl DataTable {
    /// A table of the kind of data called `kind` (`data`, as
    /// [`DataRegistry`](super::DataRegistry) has it) made from the CSV `csv`: a row
    /// for each line after the first, in their order. With it, what couldn't be read
    /// and was left out (a column no field has, a cell that isn't of its field's kind or
    /// that its field can't hold, a row with no name or a name already there, a field no
    /// column gives), one a line, for the person importing. An error if there's no first
    /// line. Unreal: `UDataTable::CreateTableFromCSVString`, which gives its problems the
    /// same way; Unity and Godot have none of their own.
    pub fn from_csv(csv: &str, kind: &str, data: &DataKind) -> Result<(DataTable, Vec<String>), String> {
        let fields = &data.fields;
        let (records, unclosed) = records(csv);
        let mut problems = Vec::new();
        let mut records = records.into_iter().filter(|(_, cells)| cells.iter().any(|cell| !cell.trim().is_empty()));
        let Some((_, header)) = records.next() else { return Err("The CSV is empty: its first line names the columns".into()) };
        // The field each column after the first is, if any.
        let mut columns: Vec<Option<String>> = Vec::new();
        for title in header.iter().skip(1) {
            let field = field_named(fields, title);
            match &field {
                None if title.trim().is_empty() => problems.push("A column has no name: left out".to_owned()),
                None => problems.push(format!("Column \"{}\" isn't a field of {kind}: left out", title.trim())),
                Some(field) if columns.iter().flatten().any(|taken| taken == field) => {
                    problems.push(format!("Column \"{}\" is {field} again: only the first is read", title.trim()));
                    columns.push(None);
                    continue;
                }
                Some(_) => {}
            }
            columns.push(field);
        }
        for (field, _) in &fields.defaults {
            if !columns.iter().flatten().any(|given| given == field) {
                problems.push(format!("No column gives \"{field}\": every row has its default"));
            }
        }
        let mut table = DataTable::new(kind);
        let mut names = HashSet::new();
        for (line, cells) in records {
            let name = cells[0].trim();
            if let Some(why) = wrong_row_name(name) {
                problems.push(format!("Line {line}: the row {why}: left out"));
                continue;
            }
            if !names.insert(row_key(name)) {
                problems.push(format!("Line {line}: there's a row \"{name}\" already: left out"));
                continue;
            }
            if cells.len() > columns.len() + 1 && cells[columns.len() + 1..].iter().any(|cell| !cell.trim().is_empty()) {
                problems.push(format!("Line {line}: more cells than the first line has columns: those after left out"));
            }
            let mut row = TableRow { name: name.to_owned(), ..Default::default() };
            for (cell, field) in cells.iter().skip(1).zip(&columns) {
                let Some(field) = field else { continue };
                match cell_value(fields, field, cell).and_then(|value| holds(data, field, value)) {
                    Ok(Some(value)) => {
                        row.fields.insert(field.clone(), value);
                    }
                    Ok(None) => {}
                    Err(why) => problems.push(format!("Line {line}, row \"{name}\": {field} {why}: its default")),
                }
            }
            table.rows.push(row);
        }
        if let Some(line) = unclosed {
            problems.push(format!("Line {line}: a quote (\") opened there isn't closed: read to the end as one cell"));
        }
        Ok((table, problems))
    }
}

impl DataTable {
    /// The table as a spreadsheet's CSV, as [`from_csv`](Self::from_csv) reads it back:
    /// a first line `Name` and the names of the fields of its kind (`fields`, its
    /// [`DataKind`]'s), then a line a row, its name and each field's value (the kind's
    /// default where the row gives none, or gives one the kind can't read). A text as
    /// it is, a list of texts one a line in its cell, other lists and values as `ron`
    /// writes them (`[1, 2]`, `(1.0, 2.0, 0.0)`), a yes or no `true` / `false`; a cell
    /// in quotes where it has a comma, a quote, a line break or spaces at an end.
    /// Lines end in `\n`. Unreal: `UDataTable::GetTableAsCSV`, the editor's Export as
    /// CSV.
    pub fn to_csv(&self, fields: &FieldList) -> String {
        let mut lines = vec![std::iter::once("Name").chain(fields.defaults.iter().map(|(name, _)| name.as_str())).map(csv_cell).collect::<Vec<_>>().join(",")];
        for row in &self.rows {
            let mut cells = vec![csv_cell(&row.name)];
            for (name, default) in &fields.defaults {
                let value = row.fields.get(name).filter(|value| fields.fits(name, value)).unwrap_or(default);
                cells.push(csv_cell(&cell_of(fields, name, value)));
            }
            lines.push(cells.join(","));
        }
        lines.join("\n") + "\n"
    }
}

/// What the cell of `field` says of `value`, as [`cell_value`] reads it back.
fn cell_of(fields: &FieldList, field: &str, value: &Value) -> String {
    let texts = fields.arrays.get(field).is_some_and(|element| matches!(element, FieldKind::Text | FieldKind::Data));
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(yes) => yes.to_string(),
        Value::Number(Number::Integer(whole)) => whole.to_string(),
        Value::Number(number) => number.into_f64().to_string(),
        Value::Seq(items) if items.is_empty() => String::new(),
        // One a line, unless a line couldn't say it (a line break in one, only blank ones,
        // which read back as none, a first one that would be read as `ron`).
        Value::Seq(items) if texts => {
            let lines: Option<Vec<&str>> = items.iter().map(|item| if let Value::String(text) = item { Some(text.as_str()) } else { None }).collect();
            match lines {
                Some(lines) if !lines.iter().any(|line| line.contains(['\n', '\r'])) && !lines.iter().all(|line| line.trim().is_empty()) && !lines[0].trim_start().starts_with('[') => lines.join("\n"),
                _ => ron::to_string(value).unwrap_or_default(),
            }
        }
        other => ron::to_string(other).unwrap_or_default(),
    }
}

/// `text` as a cell of a CSV line: in quotes, its quotes written twice, where it has a
/// comma, a quote or a line break, or spaces at an end.
fn csv_cell(text: &str) -> String {
    let quoted = text.contains([',', '"', '\n', '\r']) || text.trim() != text;
    if quoted { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_owned() }
}

/// The field the column called `title` is: of that name, or of it in any case, or of
/// the name the editor shows for it.
fn field_named(fields: &FieldList, title: &str) -> Option<String> {
    let title = title.trim();
    let names = || fields.defaults.iter().map(|(name, _)| name);
    names()
        .find(|name| *name == title)
        .or_else(|| names().find(|name| name.eq_ignore_ascii_case(title)))
        .or_else(|| names().find(|name| fields.display_name(name).eq_ignore_ascii_case(title)))
        .cloned()
}

/// What the cell `cell` of the column of `field` says, as its kind: none for an empty
/// cell that leaves the default; why not, if it can't be.
fn cell_value(fields: &FieldList, field: &str, cell: &str) -> Result<Option<Value>, String> {
    let Some(default) = fields.default_of(field) else { return Ok(None) };
    let trimmed = cell.trim();
    let value = if let Some(&element) = fields.arrays.get(field) {
        let texts = matches!(element, FieldKind::Text | FieldKind::Data);
        if trimmed.starts_with('[') {
            ron::from_str(trimmed).map_err(|e| format!("is \"{trimmed}\", not a list ({e})"))?
        } else if trimmed.is_empty() {
            Value::Seq(Vec::new())
        } else if texts {
            let line = |line: &str| Value::String(if element == FieldKind::Data { line.trim() } else { line }.to_owned());
            Value::Seq(cell.split('\n').map(line).collect())
        } else {
            ron::from_str(&format!("[{trimmed}]")).map_err(|e| format!("is \"{trimmed}\", not a list ({e})"))?
        }
    } else {
        match default {
            Value::String(_) if fields.data.contains_key(field) => Value::String(trimmed.to_owned()),
            Value::String(_) => Value::String(cell.to_owned()),
            _ if trimmed.is_empty() => return Ok(None),
            Value::Bool(_) => match trimmed.to_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Value::Bool(true),
                "false" | "no" | "off" | "0" => Value::Bool(false),
                _ => return Err(format!("is \"{trimmed}\", not true or false")),
            },
            Value::Number(Number::Integer(_)) => match trimmed.parse::<i64>() {
                Ok(whole) => Value::Number(Number::Integer(whole)),
                Err(_) => match trimmed.parse::<f64>() {
                    Ok(number) if number.fract() == 0.0 && number.abs() < 9.0e15 => Value::Number(Number::Integer(number as i64)),
                    _ => return Err(format!("is \"{trimmed}\", not a whole number")),
                },
            },
            Value::Number(_) => match trimmed.parse::<f64>() {
                Ok(number) if number.is_finite() => Value::Number(Number::new(number)),
                _ => return Err(format!("is \"{trimmed}\", not a number")),
            },
            _ => ron::from_str(trimmed).map_err(|e| format!("is \"{trimmed}\", which can't be read ({e})"))?,
        }
    };
    if fields.fits(field, &value) {
        Ok(Some(value))
    } else {
        Err(format!("is \"{trimmed}\", not of its kind"))
    }
}

/// `value` (none: the default), if the field `field` of `data` can hold it: a Rust
/// kind's field takes it as the game makes a row (a `u8` no `-1`, an `i32` nothing past
/// its size), a C++ kind's whole numbers are `int`s; why not, if it can't.
fn holds(data: &DataKind, field: &str, value: Option<Value>) -> Result<Option<Value>, String> {
    let Some(value) = value else { return Ok(None) };
    let said = || match &value {
        Value::String(text) => text.clone(),
        other => ron::to_string(other).unwrap_or_default(),
    };
    match &data.make {
        Make::Rust(make) => {
            if let Err(why) = make(&BTreeMap::from([(field.to_owned(), value.clone())])) {
                return Err(format!("is \"{}\", which it can't hold ({why})", said()));
            }
        }
        Make::Cpp(_) => {
            let whole = |value: &Value| !matches!(value, Value::Number(Number::Integer(n)) if i32::try_from(*n).is_err());
            let fits = match &value {
                Value::Seq(items) if data.fields.arrays.get(field) == Some(&FieldKind::Int) => items.iter().all(whole),
                value if matches!(data.fields.default_of(field), Some(Value::Number(Number::Integer(_)))) => whole(value),
                _ => true,
            };
            if !fits {
                return Err(format!("is \"{}\", more than a whole number (an int) holds", said()));
            }
        }
    }
    Ok(Some(value))
}

/// The records of a CSV text, each with the line it starts on (from 1) and its cells;
/// with the line of a quote left open, if one is.
fn records(text: &str) -> (Vec<(usize, Vec<String>)>, Option<usize>) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut records = Vec::new();
    let (mut cells, mut cell) = (Vec::new(), String::new());
    let (mut line, mut starts_on, mut quote_on) = (1, 1, None);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quote_on.is_some() {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quote_on = None,
                // A Windows line end in a cell is a line break.
                '\r' if chars.peek() == Some(&'\n') => {}
                c => {
                    if c == '\n' {
                        line += 1;
                    }
                    cell.push(c);
                }
            }
            continue;
        }
        match c {
            // A quote opens a cell; one inside a cell not in quotes is only a quote.
            '"' if cell.is_empty() => quote_on = Some(line),
            ',' => cells.push(std::mem::take(&mut cell)),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                cells.push(std::mem::take(&mut cell));
                records.push((starts_on, std::mem::take(&mut cells)));
                line += 1;
                starts_on = line;
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !cells.is_empty() || quote_on.is_some() {
        cells.push(cell);
        records.push((starts_on, cells));
    }
    (records, quote_on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::{ClassFields, DataAppExt, DataKind, DataRef, DataRegistry, Fields, GameData};
    use bevy::prelude::*;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Enemy {
        health: i32,
        speed: f32,
        flies: bool,
        /// One a line.
        says: Vec<String>,
        hits: Vec<f32>,
        colour: (f32, f32, f32),
        drops: DataRef<Enemy>,
        signed_by: String,
        level: u32,
    }

    impl Default for Enemy {
        fn default() -> Self {
            Self { health: 10, speed: 1.5, flies: false, says: Vec::new(), hits: vec![1.0], colour: (1.0, 1.0, 1.0), drops: default(), signed_by: "Nobody".into(), level: 1 }
        }
    }

    impl GameData for Enemy {
        fn fields(f: &mut Fields) {
            f.field("signed_by").display_name("Signed");
        }
    }

    fn enemy() -> DataKind {
        let mut app = App::new();
        app.add_data::<Enemy>();
        app.world_mut().resource_mut::<DataRegistry>().0.remove("Enemy").unwrap()
    }

    fn number(x: f64) -> Value {
        Value::Number(Number::new(x))
    }

    fn texts(all: &[&str]) -> Value {
        Value::Seq(all.iter().map(|text| Value::String((*text).to_owned())).collect())
    }

    #[test]
    fn a_csv_becomes_a_table_row_by_row() {
        let csv = "\u{feff}Name,HEALTH,speed,flies,says,hits,colour,drops,signed,level\r\n\
                   Rat,3,2.5,no,\"squeak\r\n\r\nsqueak\",\"0.5, 2\",\"(1.0, 0.5, 0.0)\", Enemies/Cat.data.ron ,\"\"\"Me\"\", I said\",2\r\n\
                   Bat,,,YES,,,,,,\r\n\
                   \r\n\
                   ,,,,\r\n\
                   Ghost";
        let (table, problems) = DataTable::from_csv(csv, "Enemy", &enemy()).unwrap();
        assert_eq!(table.kind, "Enemy");
        let names: Vec<&str> = table.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Rat", "Bat", "Ghost"], "blank lines left out");
        let rat = &table.rows[0].fields;
        assert_eq!(rat["health"], Value::Number(Number::Integer(3)), "a whole number, by the field's name in any case");
        assert_eq!((&rat["speed"], &rat["flies"]), (&number(2.5), &Value::Bool(false)));
        assert_eq!(rat["says"], texts(&["squeak", "", "squeak"]), "one a line, a Windows line end as one");
        assert_eq!(rat["hits"], Value::Seq(vec![number(0.5), Value::Number(Number::Integer(2))]));
        assert_eq!(rat["colour"], ron::from_str::<Value>("(1.0, 0.5, 0.0)").unwrap());
        assert_eq!(rat["drops"], Value::String("Enemies/Cat.data.ron".into()), "a data asset's path without spaces");
        assert_eq!(rat["signed_by"], Value::String("\"Me\", I said".into()), "by the name shown, quotes written twice");
        assert_eq!(rat["level"], Value::Number(Number::Integer(2)));
        let bat = &table.rows[1].fields;
        assert_eq!(bat.keys().collect::<Vec<_>>(), ["drops", "flies", "hits", "says", "signed_by"], "empty cells leave the defaults, but texts, lists and data assets (none)");
        assert_eq!((&bat["flies"], &bat["says"], &bat["signed_by"]), (&Value::Bool(true), &texts(&[]), &Value::String(String::new())));
        assert!(table.rows[2].fields.is_empty(), "a short line: the rest by default");
        assert!(problems.is_empty(), "{problems:?}");
        // Made into a table's file and read back, it's the same.
        assert_eq!(DataTable::from_text(&table.to_text().unwrap()).unwrap(), table);
    }

    #[test]
    fn what_cant_be_read_is_said_and_left_out() {
        let csv = "---,health,weight,health,,flies\n\
                   Rat,lots,1,4,,maybe\n\
                   rat,1,,,,\n\
                   ,2,,,,\n\
                   Cat,2.0,,,,true,extra\n\
                   Dog,2.5,,,,,\n\
                   \"Line\nBreak\",1\n\
                   Owl,\"1";
        let (table, problems) = DataTable::from_csv(csv, "Enemy", &enemy()).unwrap();
        let names: Vec<&str> = table.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Rat", "Cat", "Dog", "Owl"]);
        assert!(table.rows[0].fields.is_empty(), "{:?}", table.rows[0].fields);
        assert_eq!(table.rows[1].fields["health"], Value::Number(Number::Integer(2)), "2.0 is a whole number");
        assert!(!table.rows[2].fields.contains_key("health"));
        assert_eq!(table.rows[3].fields["health"], Value::Number(Number::Integer(1)), "what's left, as one cell");
        let expected = [
            "Column \"weight\" isn't a field of Enemy: left out",
            "Column \"health\" is health again: only the first is read",
            "A column has no name: left out",
            // (A Rust kind's fields by name; a C++ kind's in the order it adds them.)
            "No column gives \"colour\": every row has its default",
            "No column gives \"drops\": every row has its default",
            "No column gives \"hits\": every row has its default",
            "No column gives \"level\": every row has its default",
            "No column gives \"says\": every row has its default",
            "No column gives \"signed_by\": every row has its default",
            "No column gives \"speed\": every row has its default",
            "Line 2, row \"Rat\": health is \"lots\", not a whole number: its default",
            "Line 2, row \"Rat\": flies is \"maybe\", not true or false: its default",
            "Line 3: there's a row \"rat\" already: left out",
            "Line 4: the row has no name: left out",
            "Line 5: more cells than the first line has columns: those after left out",
            "Line 6, row \"Dog\": health is \"2.5\", not a whole number: its default",
            "Line 7: the row has a line break or another control character in its name: left out",
            "Line 9: a quote (\") opened there isn't closed: read to the end as one cell",
        ];
        assert_eq!(problems, expected);
        assert!(DataTable::from_csv("", "Enemy", &enemy()).is_err());
        assert!(DataTable::from_csv("\n ,\n", "Enemy", &enemy()).is_err());
        let (names_only, _) = DataTable::from_csv("Name\nA\nB", "Enemy", &enemy()).unwrap();
        assert_eq!(names_only.rows.len(), 2, "a table of names, all else by default");
    }

    #[test]
    fn a_number_its_field_cant_hold_is_said_as_the_game_would_fail_it() {
        let csv = "Name,health,level,hits,flies\nBig,99999999999,-1,\"1, 2\",on\nSmall,-5,3,,OFF";
        let (table, problems) = DataTable::from_csv(csv, "Enemy", &enemy()).unwrap();
        let big = &table.rows[0].fields;
        assert!(!big.contains_key("health") && !big.contains_key("level"), "{big:?}");
        assert_eq!((&big["hits"], &big["flies"]), (&Value::Seq(vec![Value::Number(Number::Integer(1)), Value::Number(Number::Integer(2))]), &Value::Bool(true)));
        let small = &table.rows[1].fields;
        assert_eq!((&small["health"], &small["level"], &small["flies"]), (&Value::Number(Number::Integer(-5)), &Value::Number(Number::Integer(3)), &Value::Bool(false)));
        let lines: Vec<&String> = problems.iter().filter(|problem| problem.starts_with("Line")).collect();
        assert_eq!(lines.len(), 2, "{problems:?}");
        assert!(lines[0].starts_with("Line 2, row \"Big\": health is \"99999999999\", which it can't hold (") && lines[0].ends_with("): its default"), "{}", lines[0]);
        assert!(lines[1].starts_with("Line 2, row \"Big\": level is \"-1\", which it can't hold ("), "{}", lines[1]);
        // Each row is made as the game makes it, with what's left.
        let rows: Vec<Enemy> = table.rows.iter().map(|row| Value::Map(row.fields.iter().map(|(k, v)| (Value::String(k.clone()), v.clone())).collect()).into_rust().unwrap()).collect();
        assert_eq!((rows[0].health, rows[0].level, rows[1].level), (10, 1, 3));
    }

    /// Written as CSV for a spreadsheet and read back, a table is what it was, each row
    /// with every field: its own value, or the kind's default.
    #[test]
    fn a_table_written_as_csv_reads_back_the_same() {
        let csv = "Name,health,speed,flies,says,hits,colour,drops,signed,level\n\
                   Rat,3,2.25,true,\"squeak\n\nsqueak\",\"0.5, 2\",\"(1.0, 0.5, 0.0)\",Enemies/Cat.data.ron,\"\"\"Me\"\", I said\",2\n\
                   Bat\n";
        let data = enemy();
        let (mut table, _) = DataTable::from_csv(csv, "Enemy", &data).unwrap();
        // Lines a cell can't say one a line, a value the kind can't read, a name in quotes.
        let row = |name: &str, fields: Vec<(&str, Value)>| TableRow { name: name.into(), fields: fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect() };
        table.rows.push(row("Odd, \"one\"", vec![("says", texts(&["a\nb", "c"])), ("health", Value::String("lots".into())), ("signed_by", Value::String(" spaced ".into()))]));
        table.rows.push(row("Empty line", vec![("says", texts(&[""]))]));
        table.rows.push(row("Bracket", vec![("says", texts(&["[not ron", "x"])), ("speed", number(0.1))]));
        table.rows.push(row("Empty lines", vec![("says", texts(&["", ""]))]));
        table.rows.push(row("Blank line", vec![("says", texts(&[" "]))]));
        let written = table.to_csv(&data.fields);
        let lines: Vec<&str> = written.lines().collect();
        assert_eq!(lines[0], "Name,colour,drops,flies,health,hits,level,says,signed_by,speed", "the fields by their names");
        assert_eq!(lines[1], "Rat,\"[1.0,0.5,0.0]\",Enemies/Cat.data.ron,true,3,\"[0.5,2]\",2,\"squeak", "{written}");
        assert!(written.contains("\"Odd, \"\"one\"\"\",") && written.contains("\" spaced \""), "{written}");
        assert!(written.ends_with('\n') && !written.contains('\r'));
        let (read, problems) = DataTable::from_csv(&written, "Enemy", &data).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(read.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Rat", "Bat", "Odd, \"one\"", "Empty line", "Bracket", "Empty lines", "Blank line"]);
        for (row, back) in table.rows.iter().zip(&read.rows) {
            let given = |name: &str| row.fields.get(name).filter(|value| data.fields.fits(name, value));
            let every: BTreeMap<String, Value> = data.fields.defaults.iter().map(|(name, default)| (name.clone(), given(name).unwrap_or(default).clone())).collect();
            assert_eq!(back.fields, every, "{}", row.name);
        }
    }
}
