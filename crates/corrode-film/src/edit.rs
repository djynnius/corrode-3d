//! Changing a project a little at a time: JSON Patch (RFC 6902), and
//! working out which shots a change touches.

use serde_json::Value;

use crate::project::Project;

/// One step of a path into a document.
fn steps(path: &str) -> Result<Vec<String>, String> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = path.strip_prefix('/') else {
        return Err(format!(
            "\"{path}\" is not a path: paths start with / as in /sets/diner/lights/0/lux"
        ));
    };
    Ok(rest
        .split('/')
        .map(|step| step.replace("~1", "/").replace("~0", "~"))
        .collect())
}

/// What an array has, by the ids of its entries, for error messages.
fn ids_of(list: &[Value]) -> String {
    let ids: Vec<&str> = list
        .iter()
        .filter_map(|entry| entry.get("id").or(entry.get("name"))?.as_str())
        .collect();
    if ids.is_empty() {
        format!("it has {} entries", list.len())
    } else {
        format!("it has {}", ids.join(", "))
    }
}

/// Where a step of a path lands in an array: `3`, or `@cup` for the entry
/// whose `id` (or `name`) is cup.
fn index_in(list: &[Value], step: &str, so_far: &str) -> Result<usize, String> {
    if let Some(id) = step.strip_prefix('@') {
        return list
            .iter()
            .position(|entry| {
                entry
                    .get("id")
                    .or(entry.get("name"))
                    .is_some_and(|found| found == id)
            })
            .ok_or_else(|| format!("{so_far} has nothing called \"{id}\": {}", ids_of(list)));
    }
    match step.parse::<usize>() {
        Ok(index) if index < list.len() && (step == "0" || !step.starts_with('0')) => Ok(index),
        Ok(index) => Err(format!("{so_far} has no entry {index}: {}", ids_of(list))),
        Err(_) => Err(format!(
            "{so_far} is a list, so \"{step}\" should be a number, or @ and an id as in @cup"
        )),
    }
}

/// The value at a path.
fn find<'a>(document: &'a Value, path: &str) -> Result<&'a Value, String> {
    let mut at = document;
    let mut so_far = String::new();
    for step in steps(path)? {
        let here = if so_far.is_empty() {
            "the project"
        } else {
            &so_far
        };
        at = match at {
            Value::Object(map) => map.get(&step).ok_or_else(|| {
                let keys: Vec<&str> = map.keys().map(String::as_str).collect();
                format!("{here} has no \"{step}\": it has {}", keys.join(", "))
            })?,
            Value::Array(list) => &list[index_in(list, &step, here)?],
            _ => return Err(format!("{here} is a single value, with nothing inside it")),
        };
        so_far = format!("{so_far}/{step}");
    }
    Ok(at)
}

/// The value at a path, to change.
fn find_mut<'a>(document: &'a mut Value, path: &[String]) -> Result<&'a mut Value, String> {
    let mut at = document;
    let mut so_far = String::new();
    for step in path {
        let here = if so_far.is_empty() {
            "the project".to_owned()
        } else {
            so_far.clone()
        };
        at = match at {
            Value::Object(map) => {
                let keys: Vec<String> = map.keys().cloned().collect();
                map.get_mut(step).ok_or_else(|| {
                    format!("{here} has no \"{step}\": it has {}", keys.join(", "))
                })?
            }
            Value::Array(list) => {
                let index = index_in(list, step, &here)?;
                &mut list[index]
            }
            _ => return Err(format!("{here} is a single value, with nothing inside it")),
        };
        so_far = format!("{so_far}/{step}");
    }
    Ok(at)
}

fn add(document: &mut Value, path: &str, value: Value) -> Result<(), String> {
    let mut path = steps(path)?;
    let Some(last) = path.pop() else {
        *document = value;
        return Ok(());
    };
    let so_far = format!("/{}", path.join("/"));
    match find_mut(document, &path)? {
        Value::Object(map) => {
            map.insert(last, value);
        }
        Value::Array(list) => {
            // "-" and one past the end both add at the end.
            if last == "-" || last.parse() == Ok(list.len()) {
                list.push(value);
            } else {
                let index = index_in(list, &last, &so_far)?;
                list.insert(index, value);
            }
        }
        _ => {
            return Err(format!(
                "{so_far} is a single value, so nothing can be added to it"
            ));
        }
    }
    Ok(())
}

fn remove(document: &mut Value, path: &str) -> Result<Value, String> {
    let mut path = steps(path)?;
    let Some(last) = path.pop() else {
        return Err("the whole project cannot be removed".into());
    };
    let so_far = format!("/{}", path.join("/"));
    match find_mut(document, &path)? {
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            // Keep the order of what is left.
            map.shift_remove(&last).ok_or_else(|| {
                format!(
                    "{so_far} has no \"{last}\" to remove: it has {}",
                    keys.join(", ")
                )
            })
        }
        Value::Array(list) => {
            let index = index_in(list, &last, &so_far)?;
            Ok(list.remove(index))
        }
        _ => Err(format!(
            "{so_far} is a single value, with nothing to remove"
        )),
    }
}

/// Apply a JSON Patch: a list of operations, each `{"op", "path", ...}`
/// with `op` one of add, remove, replace, move, copy or test. All of it
/// is applied or none of it.
///
/// Beyond the standard, a step of a path into a list may be `@` and an id
/// (`/sets/diner/objects/@cup/position`), which stays right when the list
/// is reordered.
pub fn apply(document: &mut Value, patch: &Value) -> Result<(), String> {
    let operations = patch.as_array().ok_or(
        "a patch is a list of operations, like [{\"op\": \"replace\", \"path\": \
         \"/camera/lens_mm\", \"value\": 50}]",
    )?;
    let mut changed = document.clone();
    for (number, operation) in operations.iter().enumerate() {
        let text = |field: &str| -> Result<&str, String> {
            operation
                .get(field)
                .and_then(Value::as_str)
                .ok_or_else(|| format!("needs \"{field}\""))
        };
        let value = || -> Result<Value, String> {
            operation
                .get("value")
                .cloned()
                .ok_or_else(|| "needs a \"value\"".to_owned())
        };
        let outcome = (|| -> Result<(), String> {
            let path = text("path")?;
            match text("op")? {
                "add" => add(&mut changed, path, value()?),
                "remove" => remove(&mut changed, path).map(|_| ()),
                "replace" => {
                    let value = value()?;
                    *find_mut(&mut changed, &steps(path)?)? = value;
                    Ok(())
                }
                "move" => {
                    let from = text("from")?;
                    if path.starts_with(&format!("{from}/")) {
                        return Err("something cannot be moved inside itself".into());
                    }
                    let value = remove(&mut changed, from)?;
                    add(&mut changed, path, value)
                }
                "copy" => {
                    let value = find(&changed, text("from")?)?.clone();
                    add(&mut changed, path, value)
                }
                "test" => {
                    let (found, wanted) = (find(&changed, path)?, value()?);
                    if *found == wanted {
                        Ok(())
                    } else {
                        Err(format!("{path} is {found}, not {wanted}"))
                    }
                }
                other => Err(format!(
                    "\"{other}\" is not an operation: use add, remove, replace, move, copy or test"
                )),
            }
        })();
        outcome.map_err(|problem| format!("operation {number}: {problem}"))?;
    }
    *document = changed;
    Ok(())
}

/// What a change to a project touches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Shots whose pictures may differ: the shot itself changed, or its
    /// set, or the camera or picture all shots share.
    pub shots: Vec<String>,
    /// Shots that are new.
    pub added: Vec<String>,
    /// Shots that are gone.
    pub removed: Vec<String>,
    /// Whether any shot that was there before now starts at another frame
    /// of the film, so that frames already rendered are numbered wrongly.
    pub retimed: bool,
}

impl Changes {
    /// Work out what differs between two versions of a project.
    pub fn between(before: &Project, after: &Project) -> Self {
        let shared = before.camera != after.camera
            || before.picture != after.picture
            || before.frame_rate != after.frame_rate;
        let old = before.shots();
        let new = after.shots();
        let mut changes = Self::default();
        for shot in &new {
            let Some(was) = old.iter().find(|was| was.shot.id == shot.shot.id) else {
                changes.added.push(shot.shot.id.clone());
                continue;
            };
            if shared
                || was.shot != shot.shot
                || was.frames != shot.frames
                || was.scene.set != shot.scene.set
                || before.sets.get(&was.scene.set) != after.sets.get(&shot.scene.set)
            {
                changes.shots.push(shot.shot.id.clone());
            }
            changes.retimed |= was.start_frame != shot.start_frame;
        }
        for was in &old {
            if !new.iter().any(|shot| shot.shot.id == was.shot.id) {
                changes.removed.push(was.shot.id.clone());
            }
        }
        changes
    }

    pub fn is_empty(&self) -> bool {
        self.shots.is_empty() && self.added.is_empty() && self.removed.is_empty() && !self.retimed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::EXAMPLE;
    use serde_json::json;

    fn example() -> Value {
        serde_json::from_str(EXAMPLE).unwrap()
    }

    fn patched(patch: Value) -> Result<Value, String> {
        let mut document = example();
        apply(&mut document, &patch)?;
        Ok(document)
    }

    #[test]
    fn applies_each_kind_of_operation() {
        let after = patched(json!([
            {"op": "replace", "path": "/camera/lens_mm", "value": 50},
            {"op": "add", "path": "/camera/iso", "value": 400},
            {"op": "remove", "path": "/sets/diner/lights/2"},
            {"op": "add", "path": "/sets/diner/lights/-", "value":
                {"id": "practical", "type": "point", "position": [1, 2, 0], "lumens": 800}},
            {"op": "add", "path": "/sets/diner/lights/0", "value":
                {"id": "first", "type": "point", "position": [0, 2, 0], "lumens": 100}},
            {"op": "copy", "from": "/sets/diner/objects/@cup", "path": "/sets/diner/objects/-"},
            {"op": "replace", "path": "/sets/diner/objects/7/id", "value": "second cup"},
            {"op": "move", "from": "/sets/diner/objects/@second cup", "path": "/sets/diner/objects/0"},
            {"op": "test", "path": "/sets/diner/objects/0/id", "value": "second cup"},
            {"op": "replace", "path": "/sequences/0/scenes/@1/shots/@1E/move/distance_m", "value": 0.8},
        ]))
        .unwrap();
        assert_eq!(after["camera"]["lens_mm"], 50);
        assert_eq!(after["camera"]["iso"], 400);
        let lights: Vec<&str> = after["sets"]["diner"]["lights"]
            .as_array()
            .unwrap()
            .iter()
            .map(|light| light["id"].as_str().unwrap())
            .collect();
        assert_eq!(lights, ["first", "key", "pendant", "practical"]);
        assert_eq!(after["sets"]["diner"]["objects"][0]["id"], "second cup");
        assert_eq!(
            after["sets"]["diner"]["objects"].as_array().unwrap().len(),
            8
        );
        let shot = &after["sequences"][0]["scenes"][0]["shots"][4];
        assert_eq!(shot["move"]["distance_m"], 0.8);
        // What was not touched keeps its order.
        let keys: Vec<&String> = after.as_object().unwrap().keys().collect();
        let before = example();
        assert_eq!(keys, before.as_object().unwrap().keys().collect::<Vec<_>>());
        // It is still a project.
        Project::from_json(&after.to_string()).unwrap();
    }

    #[test]
    fn a_patch_that_fails_changes_nothing_and_says_where() {
        let mut document = example();
        let problem = apply(
            &mut document,
            &json!([
                {"op": "replace", "path": "/camera/lens_mm", "value": 50},
                {"op": "replace", "path": "/sets/diner/objects/@mug/position", "value": [0, 0, 0]},
            ]),
        )
        .unwrap_err();
        assert_eq!(
            problem,
            "operation 1: /sets/diner/objects has nothing called \"mug\": it has floor, back \
             wall, side wall, counter, cup, MARA, JOE"
        );
        assert_eq!(document, example());

        for (patch, expected) in [
            (json!({"op": "add"}), "a patch is a list of operations"),
            (
                json!([{"op": "add", "path": "/name"}]),
                "operation 0: needs a \"value\"",
            ),
            (
                json!([{"op": "bend", "path": "/name"}]),
                "\"bend\" is not an operation",
            ),
            (json!([{"path": "/name"}]), "operation 0: needs \"op\""),
            (
                json!([{"op": "remove", "path": "camera"}]),
                "\"camera\" is not a path: paths start with /",
            ),
            (
                json!([{"op": "remove", "path": "/camera/lense"}]),
                "/camera has no \"lense\" to remove: it has filmback, lens_mm",
            ),
            (
                json!([{"op": "replace", "path": "/sets/dinner/lights", "value": []}]),
                "/sets has no \"dinner\": it has diner",
            ),
            (
                json!([{"op": "remove", "path": "/sets/diner/lights/9"}]),
                "/sets/diner/lights has no entry 9: it has key, pendant, window",
            ),
            (
                json!([{"op": "replace", "path": "/sets/diner/lights/key/lux", "value": 1}]),
                "\"key\" should be a number, or @ and an id as in @cup",
            ),
            (
                json!([{"op": "test", "path": "/name", "value": "Dinner"}]),
                "/name is \"Diner\", not \"Dinner\"",
            ),
            (
                json!([{"op": "move", "from": "/sets", "path": "/sets/diner/x"}]),
                "cannot be moved inside itself",
            ),
            (
                json!([{"op": "add", "path": "/name/first", "value": 1}]),
                "/name is a single value, so nothing can be added to it",
            ),
        ] {
            let problem = patched(patch).unwrap_err();
            assert!(
                problem.contains(expected),
                "wanted {expected:?} in {problem:?}"
            );
        }
    }

    #[test]
    fn says_which_shots_a_change_touches() {
        let before = Project::from_json(EXAMPLE).unwrap();
        let after =
            |patch: Value| Project::from_json(&patched(patch).unwrap().to_string()).unwrap();
        let all = ["1A", "1B", "1C", "1D", "1E", "1F"];

        // One shot's own description.
        let changes = Changes::between(
            &before,
            &after(json!([{"op": "replace",
                "path": "/sequences/0/scenes/0/shots/@1C/size", "value": "close-up"}])),
        );
        assert_eq!(changes.shots, ["1C"]);
        assert!(!changes.retimed && changes.added.is_empty() && changes.removed.is_empty());

        // The set, or the camera they share, touches every shot on it.
        for patch in [
            json!([{"op": "replace", "path": "/sets/diner/lights/@key/candela", "value": 900}]),
            json!([{"op": "replace", "path": "/camera/lens_mm", "value": 40}]),
            json!([{"op": "replace", "path": "/picture/height", "value": 1080}]),
        ] {
            assert_eq!(Changes::between(&before, &after(patch)).shots, all);
        }

        // Notes on a scene, or the project's name, touch none.
        let changes = Changes::between(
            &before,
            &after(json!([
                {"op": "replace", "path": "/name", "value": "Diner, night"},
                {"op": "replace", "path": "/sequences/0/scenes/0/notes", "value": "Later."},
            ])),
        );
        assert!(changes.is_empty(), "{changes:?}");

        // A longer shot changes itself and moves every shot after it.
        let changes = Changes::between(
            &before,
            &after(json!([{"op": "replace",
                "path": "/sequences/0/scenes/0/shots/@1B/seconds", "value": 4}])),
        );
        assert_eq!(changes.shots, ["1B"]);
        assert!(changes.retimed);

        // Shots come and go.
        let changes = Changes::between(
            &before,
            &after(json!([
                {"op": "remove", "path": "/sequences/0/scenes/0/shots/@1F"},
                {"op": "add", "path": "/sequences/0/scenes/0/shots/-", "value":
                    {"id": "1G", "subject": "JOE", "size": "medium"}},
            ])),
        );
        assert_eq!(changes.added, ["1G"]);
        assert_eq!(changes.removed, ["1F"]);
        assert!(changes.shots.is_empty());
    }
}
