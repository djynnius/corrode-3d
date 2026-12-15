//! Turning a shot list written as a table into shots.
//!
//! Shot lists come as spreadsheets with whatever headings and wording
//! their writer liked. This reads the common ones and says plainly what it
//! could not place, so that nothing is lost and nothing is guessed.

use serde_json::{Map, Value, json};

/// Split text into rows of cells. The separator is a comma, semicolon or
/// tab, whichever the first line uses most; cells may be quoted, with
/// doubled quotes for a quote inside.
pub fn parse_table(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first = text.lines().next().unwrap_or("");
    let separator = [',', ';', '\t']
        .into_iter()
        .max_by_key(|candidate| first.matches(*candidate).count())
        .unwrap_or(',');

    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if quoted {
            if letter == '"' {
                if letters.peek() == Some(&'"') {
                    letters.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cell.push(letter);
            }
        } else if letter == '"' && cell.trim().is_empty() {
            cell.clear();
            quoted = true;
        } else if letter == separator {
            row.push(std::mem::take(&mut cell).trim().to_owned());
        } else if letter == '\n' {
            row.push(std::mem::take(&mut cell).trim().to_owned());
            rows.push(std::mem::take(&mut row));
        } else if letter != '\r' {
            cell.push(letter);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell.trim().to_owned());
        rows.push(row);
    }
    rows.retain(|row| row.iter().any(|cell| !cell.is_empty()));
    rows
}

/// What a column of a shot list holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Id,
    Scene,
    Size,
    Angle,
    Lens,
    Move,
    Notes,
    Seconds,
    Frames,
    Subject,
}

/// Letters and digits only, in lower case, so that `Shot #`, `shot_no`
/// and `SHOT NO.` are alike.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|letter| letter.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn column_of(heading: &str) -> Option<Column> {
    Some(match plain(heading).as_str() {
        "shot" | "shotno" | "shotnumber" | "shotid" | "id" | "no" | "number" | "" => {
            if heading.trim().is_empty() {
                return None;
            }
            Column::Id
        }
        "scene" | "sc" | "sceneno" | "scenenumber" => Column::Scene,
        "size" | "shotsize" | "framing" | "shottype" | "type" => Column::Size,
        "angle" | "cameraangle" => Column::Angle,
        "lens" | "lensmm" | "focallength" | "focallengthmm" | "mm" => Column::Lens,
        "move" | "movement" | "cameramove" | "cameramovement" => Column::Move,
        "description" | "desc" | "notes" | "note" | "action" | "details" => Column::Notes,
        "duration" | "seconds" | "secs" | "length" | "time" | "durations" | "durationsec"
        | "durationseconds" => Column::Seconds,
        "frames" => Column::Frames,
        "subject" | "character" | "characters" | "cast" => Column::Subject,
        _ => return None,
    })
}

/// The shot size a shot list's wording means, in the project's terms.
pub fn size_named(text: &str) -> Option<&'static str> {
    Some(match plain(text).trim_end_matches("shot") {
        "ews" | "xws" | "els" | "xls" | "extremewide" | "extremelong" | "verywide" => {
            "extreme-wide"
        }
        "ws" | "ls" | "wide" | "long" | "establishing" | "est" | "master" => "wide",
        "fs" | "full" | "fullbody" | "fulllength" => "full",
        "cowboy" | "mws" | "mls" | "mediumwide" | "mediumlong" | "american" => "cowboy",
        "ms" | "medium" | "mid" | "waist" => "medium",
        "mcu" | "mediumcloseup" | "mediumclose" => "medium-close-up",
        "cu" | "closeup" | "close" => "close-up",
        "ecu" | "xcu" | "bcu" | "extremecloseup" | "bigcloseup" | "extremeclose" => {
            "extreme-close-up"
        }
        "insert" | "ins" | "detail" => "insert",
        _ => return None,
    })
}

pub fn angle_named(text: &str) -> Option<&'static str> {
    Some(match plain(text).trim_end_matches("angle") {
        "eyelevel" | "eye" | "level" | "neutral" | "straighton" => "eye-level",
        "high" | "ha" | "lookingdown" => "high",
        "low" | "la" | "lookingup" | "wormseye" | "wormseyeview" => "low",
        "overhead" | "topdown" | "birdseye" | "birdseyeview" | "top" | "godseye" => "overhead",
        _ => return None,
    })
}

/// The camera move a shot list's wording means, or `Some(None)` for a
/// camera that stays put.
pub fn move_named(text: &str) -> Option<Option<&'static str>> {
    let plain = plain(text);
    let direction = |forward: &'static str, back: &'static str| {
        if plain.ends_with("in") || plain.ends_with("up") || plain.ends_with("left") {
            forward
        } else {
            back
        }
    };
    let ends = |endings: &[&str]| endings.iter().any(|ending| plain.ends_with(ending));
    let starts = |beginnings: &[&str]| beginnings.iter().any(|start| plain.starts_with(start));
    Some(Some(match () {
        () if matches!(
            plain.as_str(),
            "" | "static"
                | "none"
                | "lockedoff"
                | "lockoff"
                | "fixed"
                | "still"
                | "tripod"
                | "sticks"
                | "locked"
        ) =>
        {
            return Some(None);
        }
        () if starts(&["push", "dolly", "trackin", "trackout", "pull"]) && ends(&["in", "out"]) => {
            direction("push-in", "pull-out")
        }
        () if matches!(plain.as_str(), "push" | "pushin") => "push-in",
        () if matches!(plain.as_str(), "pull" | "pullback") => "pull-out",
        () if starts(&["truck", "track", "crab", "dolly", "slide"]) && ends(&["left", "right"]) => {
            direction("truck-left", "truck-right")
        }
        () if starts(&["pedestal", "ped", "crane", "boom", "jib"]) && ends(&["up", "down"]) => {
            direction("pedestal-up", "pedestal-down")
        }
        () if starts(&["pan"]) && ends(&["left", "right"]) => direction("pan-left", "pan-right"),
        () if starts(&["tilt"]) && ends(&["up", "down"]) => direction("tilt-up", "tilt-down"),
        () if starts(&["arc", "orbit"]) && ends(&["left", "right"]) => {
            direction("arc-left", "arc-right")
        }
        () => return None,
    }))
}

/// The first number in text such as `35mm` or `T2.8`.
fn number_in(text: &str) -> Option<f64> {
    let start = text.find(|letter: char| letter.is_ascii_digit())?;
    let rest = &text[start..];
    let end = rest
        .find(|letter: char| !(letter.is_ascii_digit() || letter == '.'))
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// A length of time in seconds, from `4`, `4s`, `4.5 sec`, `0:04` or
/// `00:01:30`.
pub fn seconds_in(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.contains(':') {
        let mut total = 0.0;
        for part in text.split(':') {
            total = total * 60.0 + part.trim().parse::<f64>().ok()?;
        }
        return Some(total);
    }
    let value = number_in(text)?;
    let unit = plain(text.trim_start_matches(|letter: char| !letter.is_alphabetic()));
    Some(match unit.as_str() {
        "m" | "min" | "mins" | "minute" | "minutes" => value * 60.0,
        "f" | "fr" | "frames" | "frame" => return None,
        _ => value,
    })
}

/// One row of a shot list as a shot of a project.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The shot, ready to go into a scene's `shots`.
    pub shot: Map<String, Value>,
    /// The scene the row names, if the list has a column for it.
    pub scene: Option<String>,
}

/// A shot list read from a table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShotList {
    pub rows: Vec<Row>,
    /// What could not be placed, and where it was put instead.
    pub warnings: Vec<String>,
}

/// Read a shot list from rows of cells, the first of which holds the
/// headings. `subjects` are the things on the set that a shot may name;
/// a subject that is not among them is kept in the shot's notes.
pub fn from_table(table: &[Vec<String>], subjects: &[String]) -> Result<ShotList, String> {
    let Some(headings) = table.first() else {
        return Err("the shot list is empty".into());
    };
    let columns: Vec<Option<Column>> = headings.iter().map(|heading| column_of(heading)).collect();
    if !columns.contains(&Some(Column::Id)) && !columns.contains(&Some(Column::Notes)) {
        return Err(format!(
            "the first row should hold headings such as shot, size, angle, lens, move, description and duration; it holds: {}",
            headings.join(", ")
        ));
    }
    let mut list = ShotList::default();
    for (index, heading) in headings.iter().enumerate() {
        if columns[index].is_none() && !heading.trim().is_empty() {
            list.warnings.push(format!(
                "column \"{heading}\" is not one this reads; its cells were added to each shot's notes"
            ));
        }
    }

    for (line, cells) in table.iter().enumerate().skip(1) {
        let mut shot = Map::new();
        let mut notes: Vec<String> = Vec::new();
        let mut asides: Vec<String> = Vec::new();
        let mut scene = None;
        let mut id = None;
        for (index, cell) in cells.iter().enumerate() {
            let cell = cell.trim();
            if cell.is_empty() {
                continue;
            }
            let heading = headings.get(index).map_or("", |heading| heading.trim());
            let mut unplaced = |list: &mut ShotList, what: &str| {
                asides.push(format!("{heading}: {cell}"));
                list.warnings.push(format!(
                    "row {}: {what} \"{cell}\" is not one this knows; it was kept in the notes",
                    line + 1
                ));
            };
            match columns.get(index).copied().flatten() {
                Some(Column::Id) => id = Some(cell.to_owned()),
                Some(Column::Scene) => scene = Some(cell.to_owned()),
                Some(Column::Notes) => notes.push(cell.to_owned()),
                Some(Column::Size) => match size_named(cell) {
                    Some(size) => {
                        shot.insert("size".into(), size.into());
                    }
                    None => unplaced(&mut list, "the size"),
                },
                Some(Column::Angle) => match angle_named(cell) {
                    Some(angle) => {
                        shot.insert("angle".into(), angle.into());
                    }
                    None => unplaced(&mut list, "the angle"),
                },
                Some(Column::Move) => match move_named(cell) {
                    Some(Some(kind)) => {
                        shot.insert("move".into(), json!({ "type": kind }));
                    }
                    Some(None) => {}
                    None => unplaced(&mut list, "the move"),
                },
                Some(Column::Lens) => match number_in(cell) {
                    Some(lens) if lens > 0.0 => {
                        shot.insert("lens_mm".into(), json!(lens));
                    }
                    _ => unplaced(&mut list, "the lens"),
                },
                Some(Column::Seconds) => match seconds_in(cell) {
                    Some(seconds) if seconds > 0.0 => {
                        shot.insert("seconds".into(), json!(seconds));
                    }
                    _ => unplaced(&mut list, "the duration"),
                },
                Some(Column::Frames) => match cell.parse::<u32>() {
                    Ok(frames) if frames > 0 => {
                        shot.insert("frames".into(), json!(frames));
                    }
                    _ => unplaced(&mut list, "the number of frames"),
                },
                Some(Column::Subject) => {
                    match subjects.iter().find(|known| plain(known) == plain(cell)) {
                        Some(known) => {
                            shot.insert("subject".into(), known.as_str().into());
                        }
                        None => asides.push(format!("{heading}: {cell}")),
                    }
                }
                None => asides.push(if heading.is_empty() {
                    cell.to_owned()
                } else {
                    format!("{heading}: {cell}")
                }),
            }
        }
        notes.extend(asides.into_iter().map(|aside| format!("[{aside}]")));
        let mut whole = Map::new();
        whole.insert(
            "id".into(),
            id.unwrap_or_else(|| format!("row-{}", line + 1)).into(),
        );
        if !notes.is_empty() {
            whole.insert("notes".into(), notes.join(" ").into());
        }
        // A shot cannot have both; frames are the more exact.
        if shot.contains_key("frames") {
            shot.remove("seconds");
        }
        whole.extend(shot);
        list.rows.push(Row { shot: whole, scene });
    }
    if list.rows.is_empty() {
        return Err("the shot list has headings but no shots".into());
    }
    Ok(list)
}

/// Read a shot list from JSON: a list of objects, or an object with a
/// list under `shots`, each with keys like a table's headings.
pub fn from_json(text: &str, subjects: &[String]) -> Result<ShotList, String> {
    let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let rows = match &value {
        Value::Array(rows) => rows,
        Value::Object(object) => object
            .get("shots")
            .and_then(Value::as_array)
            .ok_or("expected a list of shots, or an object with a list under \"shots\"")?,
        _ => return Err("expected a list of shots".into()),
    };
    let mut headings: Vec<String> = Vec::new();
    for row in rows {
        let object = row.as_object().ok_or("each shot should be an object")?;
        for key in object.keys() {
            if !headings.contains(key) {
                headings.push(key.clone());
            }
        }
    }
    let mut table = vec![headings.clone()];
    for row in rows {
        table.push(
            headings
                .iter()
                .map(|heading| match row.get(heading) {
                    Some(Value::String(text)) => text.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(other) => other.to_string(),
                })
                .collect(),
        );
    }
    from_table(&table, subjects)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tables_with_quotes_and_other_separators() {
        let table = parse_table(
            "Shot,Description\r\n1A,\"Mara enters, slowly\"\n1B,\"She says \"\"no\"\"\"\n\n1C,\"two\nlines\"\n",
        );
        assert_eq!(
            table,
            [
                vec!["Shot", "Description"],
                vec!["1A", "Mara enters, slowly"],
                vec!["1B", "She says \"no\""],
                vec!["1C", "two\nlines"],
            ]
        );
        assert_eq!(parse_table("a;b;c\n1;2,5;3")[1], ["1", "2,5", "3"]);
        assert_eq!(parse_table("\u{feff}a\tb\n1\t2")[0], ["a", "b"]);
        assert_eq!(parse_table("a,b\n1,")[1], ["1", ""]);
        assert!(parse_table("").is_empty());
    }

    #[test]
    fn understands_how_shot_lists_word_things() {
        for (text, size) in [
            ("MCU", "medium-close-up"),
            ("Medium Close-Up", "medium-close-up"),
            ("WS", "wide"),
            ("Wide Shot", "wide"),
            ("ECU", "extreme-close-up"),
            ("Extreme wide shot", "extreme-wide"),
            ("cowboy", "cowboy"),
            ("Full shot", "full"),
            ("CU", "close-up"),
            ("close up", "close-up"),
            ("MS", "medium"),
            ("Insert", "insert"),
        ] {
            assert_eq!(size_named(text), Some(size), "{text}");
        }
        assert_eq!(size_named("two shot"), None);
        assert_eq!(angle_named("High Angle"), Some("high"));
        assert_eq!(angle_named("eye level"), Some("eye-level"));
        assert_eq!(angle_named("Bird's eye"), Some("overhead"));
        assert_eq!(angle_named("dutch"), None);
        for (text, kind) in [
            ("Push in", Some("push-in")),
            ("Dolly out", Some("pull-out")),
            ("dolly in", Some("push-in")),
            ("Track left", Some("truck-left")),
            ("truck right", Some("truck-right")),
            ("Crane up", Some("pedestal-up")),
            ("Ped down", Some("pedestal-down")),
            ("PAN RIGHT", Some("pan-right")),
            ("tilt up", Some("tilt-up")),
            ("Orbit left", Some("arc-left")),
            ("Static", None),
            ("locked off", None),
        ] {
            assert_eq!(move_named(text), Some(kind), "{text}");
        }
        assert_eq!(move_named("zoom in"), None);
        assert_eq!(move_named("handheld"), None);
        for (text, seconds) in [
            ("4", 4.0),
            ("4s", 4.0),
            ("2.5 sec", 2.5),
            ("0:04", 4.0),
            ("00:01:30", 90.0),
            ("2 min", 120.0),
        ] {
            assert_eq!(seconds_in(text), Some(seconds), "{text}");
        }
        assert_eq!(seconds_in("48 frames"), None);
        assert_eq!(seconds_in("a while"), None);
    }

    #[test]
    fn turns_rows_into_shots_and_keeps_what_it_cannot_place() {
        let table = parse_table(
            "Shot #,Scene,Shot Size,Angle,Lens,Movement,Description,Duration,Character,Gear\n\
             1A,Diner,WS,Eye level,24mm,Static,Mara walks in,5s,Mara,Dolly\n\
             1B,Diner,Two shot,Dutch,,Zoom in,They talk,0:08,The cook,\n\
             ,,CU,,85,Push in,,,,\n",
        );
        let list = from_table(&table, &["MARA".to_owned(), "JOE".to_owned()]).unwrap();
        assert_eq!(list.rows.len(), 3);
        assert_eq!(
            Value::Object(list.rows[0].shot.clone()),
            json!({
                "id": "1A",
                "notes": "Mara walks in [Gear: Dolly]",
                "size": "wide",
                "angle": "eye-level",
                "lens_mm": 24.0,
                "seconds": 5.0,
                "subject": "MARA",
            })
        );
        assert_eq!(list.rows[0].scene.as_deref(), Some("Diner"));
        assert_eq!(
            Value::Object(list.rows[1].shot.clone()),
            json!({
                "id": "1B",
                "notes": "They talk [Shot Size: Two shot] [Angle: Dutch] [Movement: Zoom in] [Character: The cook]",
                "seconds": 8.0,
            })
        );
        assert_eq!(
            Value::Object(list.rows[2].shot.clone()),
            json!({
                "id": "row-4",
                "size": "close-up",
                "lens_mm": 85.0,
                "move": { "type": "push-in" },
            })
        );
        assert_eq!(list.rows[2].scene, None);
        let warnings = list.warnings.join("\n");
        assert!(warnings.contains("column \"Gear\""), "{warnings}");
        assert!(
            warnings.contains("row 3: the size \"Two shot\""),
            "{warnings}"
        );
        assert!(
            warnings.contains("row 3: the move \"Zoom in\""),
            "{warnings}"
        );
        assert_eq!(list.warnings.len(), 4, "{warnings}");
    }

    #[test]
    fn reads_the_same_from_json() {
        let list = from_json(
            r#"{ "shots": [
                { "shot": "7", "size": "MCU", "lens": 50, "duration": 3, "description": "Joe looks up" },
                { "shot": "8", "frames": 48, "duration": 9, "move": "pan left" }
            ] }"#,
            &[],
        )
        .unwrap();
        assert_eq!(
            Value::Object(list.rows[0].shot.clone()),
            json!({ "id": "7", "notes": "Joe looks up", "size": "medium-close-up", "lens_mm": 50.0, "seconds": 3.0 })
        );
        assert_eq!(
            Value::Object(list.rows[1].shot.clone()),
            json!({ "id": "8", "frames": 48, "move": { "type": "pan-left" } })
        );
        assert!(list.warnings.is_empty());
        assert!(from_json("[1, 2]", &[]).is_err());
        assert!(from_json("{}", &[]).is_err());
    }

    #[test]
    fn a_table_without_headings_is_refused() {
        let error = from_table(&parse_table("1A,wide,24\n1B,close,85"), &[]).unwrap_err();
        assert!(error.contains("headings"), "{error}");
        assert!(from_table(&parse_table("shot,size"), &[]).is_err());
        assert!(from_table(&[], &[]).is_err());
    }
}
