//! How a show's scenes and groups are in one another (SPEC §7.6, §7.7; built
//! in v0.4.46 row 60), and what of it cannot be drawn.
//!
//! Preflight names it, and the engine refuses the load on the same words.

use std::collections::{HashMap, HashSet};

/// How many scenes may be in one another below the one that is shown (§7.7).
pub const DEEPEST: usize = 4;

/// How many scenes and groups may be in one scene or overlay, with those that
/// are in them: each is a picture of the whole frame, drawn before it is used.
pub const MOST: usize = 8;

/// A scene, or an overlay.
struct Holder<'a> {
    what: &'static str,
    id: &'a str,
    elements: Vec<&'a serde_json::Value>,
}

impl<'a> Holder<'a> {
    fn all(manifest: &'a serde_json::Value) -> Vec<Self> {
        let of = |key, what| {
            list(manifest.get(key)).map(move |h| Holder {
                what,
                id: text(h, "id"),
                elements: list(h.get("elements")).collect(),
            })
        };
        of("scenes", "scene")
            .chain(of("overlays", "overlay"))
            .collect()
    }

    fn of_kind(&self, kind: &'static str) -> impl Iterator<Item = &'a serde_json::Value> + '_ {
        let elements = self.elements.iter().copied();
        elements.filter(move |e| text(e, "kind") == kind)
    }

    /// The scenes that are in it, once for each time.
    fn scenes(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.of_kind("sceneRef").map(|e| text(e, "sceneRef"))
    }
}

fn list(v: Option<&serde_json::Value>) -> impl Iterator<Item = &serde_json::Value> {
    v.and_then(|v| v.as_array()).into_iter().flatten()
}

fn text<'a>(v: &'a serde_json::Value, key: &str) -> &'a str {
    v.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

/// What refuses the package, each by its name.
pub fn refusals(manifest: &serde_json::Value) -> Vec<String> {
    let holders = Holder::all(manifest);
    let mut out: Vec<String> = holders.iter().flat_map(groups).collect();
    let scenes: HashMap<&str, &Holder> = holders
        .iter()
        .filter(|h| h.what == "scene")
        .map(|h| (h.id, h))
        .collect();
    for h in scenes_in_order(&holders) {
        for e in h.of_kind("sceneRef") {
            let of = text(e, "sceneRef");
            if !scenes.contains_key(of) {
                out.push(format!(
                    "sceneInScene: scene \"{}\" element \"{}\" shows scene \"{of}\", which the show does not have (SPEC §7.7)",
                    h.id,
                    text(e, "id")
                ));
            }
        }
    }
    if let Some(circle) = circle(&holders, &scenes) {
        out.push(format!(
            "sceneCircle: {}: a scene cannot be in itself (SPEC §7.7)",
            circle.join(" → ")
        ));
        return out;
    }
    let mut known = HashMap::new();
    for h in &holders {
        let (deep, many) = size(h, &scenes, &mut known);
        if deep > DEEPEST {
            out.push(format!(
                "sceneTooDeep: {} \"{}\" has scenes in one another {deep} deep, and {DEEPEST} is the most (SPEC §7.7)",
                h.what, h.id
            ));
        }
        if many > MOST {
            out.push(format!(
                "sceneTooMuch: {} \"{}\" has {many} scenes and groups in it, with those in them, and {MOST} is the most (SPEC §7.7)",
                h.what, h.id
            ));
        }
    }
    out
}

fn scenes_in_order<'a, 'b>(holders: &'b [Holder<'a>]) -> impl Iterator<Item = &'b Holder<'a>> {
    holders.iter().filter(|h| h.what == "scene")
}

/// What is wrong with the groups of one scene or overlay.
fn groups(h: &Holder) -> Vec<String> {
    let mut out = Vec::new();
    let there: HashSet<&str> = h.elements.iter().map(|e| text(e, "id")).collect();
    let mut group_of: HashMap<&str, &str> = HashMap::new();
    for g in h.of_kind("group") {
        let id = text(g, "id");
        let mut wrong = |why: String| {
            out.push(format!(
                "groupChild: {} \"{}\" group \"{id}\" {why} (SPEC §7.6)",
                h.what, h.id
            ));
        };
        for child in list(g.get("children")).filter_map(|c| c.as_str()) {
            if !there.contains(child) {
                wrong(format!("has \"{child}\", which is not in the {}", h.what));
            } else if let Some(other) = group_of.insert(child, id) {
                wrong(format!("has \"{child}\", which is in \"{other}\" too"));
            }
        }
    }
    for g in h.of_kind("group") {
        let id = text(g, "id");
        let mut at = id;
        // Each group is in one other at the most: as many steps as there are.
        for _ in 0..h.elements.len() {
            match group_of.get(at) {
                Some(up) if *up == id => {
                    out.push(format!(
                        "groupCircle: {} \"{}\" group \"{id}\" is in itself (SPEC §7.6)",
                        h.what, h.id
                    ));
                    return out;
                }
                Some(up) => at = up,
                None => break,
            }
        }
    }
    out
}

/// Scenes that are in one another in a circle, the first of them again at the
/// end.
fn circle<'a>(holders: &[Holder<'a>], scenes: &HashMap<&str, &Holder<'a>>) -> Option<Vec<&'a str>> {
    fn go<'a>(
        id: &'a str,
        scenes: &HashMap<&str, &Holder<'a>>,
        path: &mut Vec<&'a str>,
        done: &mut HashSet<&'a str>,
    ) -> Option<Vec<&'a str>> {
        if let Some(at) = path.iter().position(|p| *p == id) {
            let mut circle = path[at..].to_vec();
            circle.push(id);
            return Some(circle);
        }
        if !done.insert(id) {
            return None;
        }
        path.push(id);
        let found = scenes
            .get(id)
            .and_then(|h| h.scenes().find_map(|of| go(of, scenes, path, done)));
        path.pop();
        found
    }
    let mut done = HashSet::new();
    scenes_in_order(holders).find_map(|h| go(h.id, scenes, &mut Vec::new(), &mut done))
}

/// How deep the scenes in it are in one another, and how many scenes and
/// groups it has with those. Only where there is no circle.
fn size<'a>(
    h: &Holder<'a>,
    scenes: &HashMap<&str, &Holder<'a>>,
    known: &mut HashMap<&'a str, (usize, usize)>,
) -> (usize, usize) {
    if let (true, Some(size)) = (h.what == "scene", known.get(h.id)) {
        return *size;
    }
    let mut deep = 0;
    let mut many = h.of_kind("group").count();
    for of in h.scenes() {
        let (d, m) = scenes.get(of).map_or((0, 0), |s| size(s, scenes, known));
        deep = deep.max(d + 1);
        many = many.saturating_add(m).saturating_add(1);
    }
    if h.what == "scene" {
        known.insert(h.id, (deep, many));
    }
    (deep, many)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Scenes, each with the scenes that are in it.
    fn show(scenes: &[(&str, &[&str])]) -> serde_json::Value {
        let scenes: Vec<_> = scenes
            .iter()
            .map(|(id, has)| {
                let elements: Vec<_> = has
                    .iter()
                    .enumerate()
                    .map(|(n, of)| json!({ "id": format!("e{n}"), "kind": "sceneRef", "sceneRef": of }))
                    .collect();
                json!({ "id": id, "elements": elements })
            })
            .collect();
        json!({ "scenes": scenes })
    }

    fn names(manifest: &serde_json::Value) -> Vec<String> {
        let name = |r: &String| r.split(':').next().unwrap_or("").to_string();
        refusals(manifest).iter().map(name).collect()
    }

    #[test]
    fn four_scenes_in_one_another_are_drawn_and_five_are_not() {
        let four = show(&[
            ("A", &["B"]),
            ("B", &["C"]),
            ("C", &["D"]),
            ("D", &["E"]),
            ("E", &[]),
        ]);
        assert_eq!(refusals(&four), Vec::<String>::new());
        let mut five = four;
        five["scenes"][4]["elements"] = json!([{ "id": "x", "kind": "sceneRef", "sceneRef": "F" }]);
        let scenes = five["scenes"].as_array_mut().expect("scenes");
        scenes.push(json!({ "id": "F", "elements": [] }));
        assert_eq!(
            refusals(&five),
            ["sceneTooDeep: scene \"A\" has scenes in one another 5 deep, and 4 is the most (SPEC §7.7)"]
        );
        // An overlay has them in it as a scene does.
        five["overlays"] = json!([{ "id": "O", "elements": [
            { "id": "x", "kind": "sceneRef", "sceneRef": "B" }
        ] }]);
        assert_eq!(names(&five), ["sceneTooDeep", "sceneTooDeep"]);
    }

    #[test]
    fn a_scene_in_itself_is_named_by_the_way_round() {
        assert_eq!(
            refusals(&show(&[("A", &["A"])])),
            ["sceneCircle: A → A: a scene cannot be in itself (SPEC §7.7)"]
        );
        let round = show(&[("X", &["A"]), ("A", &["B", "C"]), ("B", &[]), ("C", &["A"])]);
        assert_eq!(
            refusals(&round),
            ["sceneCircle: A → C → A: a scene cannot be in itself (SPEC §7.7)"]
        );
        // Two ways to one scene are no circle.
        let two = show(&[("A", &["B", "C"]), ("B", &["D"]), ("C", &["D"]), ("D", &[])]);
        assert_eq!(refusals(&two), Vec::<String>::new());
    }

    #[test]
    fn a_scene_the_show_has_not_is_named() {
        assert_eq!(
            refusals(&show(&[("A", &["GONE"])])),
            ["sceneInScene: scene \"A\" element \"e0\" shows scene \"GONE\", which the show does not have (SPEC §7.7)"]
        );
    }

    #[test]
    fn eight_scenes_and_groups_are_drawn_and_nine_are_not() {
        // Four, and each of them has one: eight.
        let mut m = show(&[("A", &["B", "B", "B", "B"]), ("B", &["C"]), ("C", &[])]);
        assert_eq!(refusals(&m), Vec::<String>::new());
        let has = m["scenes"][0]["elements"].as_array_mut().expect("elements");
        has.push(json!({ "id": "g", "kind": "group", "children": ["e0"] }));
        assert_eq!(
            refusals(&m),
            ["sceneTooMuch: scene \"A\" has 9 scenes and groups in it, with those in them, and 8 is the most (SPEC §7.7)"]
        );
        // As many as it says, and it is found at once.
        let doubles: Vec<String> = (0..60).map(|n| format!("S{n}")).collect();
        let twice: Vec<[&str; 2]> = doubles[1..].iter().map(|s| [s.as_str(); 2]).collect();
        let mut scenes: Vec<(&str, &[&str])> = Vec::new();
        for (n, id) in doubles.iter().enumerate() {
            scenes.push((id, twice.get(n).map_or(&[], |t| t.as_slice())));
        }
        assert!(names(&show(&scenes)).contains(&"sceneTooMuch".to_string()));
    }

    #[test]
    fn a_group_has_what_is_beside_it_once_and_never_itself() {
        let with = |elements: serde_json::Value| json!({ "scenes": [{ "id": "A", "elements": elements }] });
        let good = with(json!([
            { "id": "cam", "kind": "camera" }, { "id": "name", "kind": "graphic" },
            { "id": "in", "kind": "group", "children": ["name"] },
            { "id": "g", "kind": "group", "children": ["cam", "in"] }
        ]));
        assert_eq!(refusals(&good), Vec::<String>::new());
        let bad = with(json!([
            { "id": "cam", "kind": "camera" },
            { "id": "g", "kind": "group", "children": ["cam", "gone"] },
            { "id": "h", "kind": "group", "children": ["cam"] }
        ]));
        assert_eq!(
            refusals(&bad),
            [
                "groupChild: scene \"A\" group \"g\" has \"gone\", which is not in the scene (SPEC §7.6)",
                "groupChild: scene \"A\" group \"h\" has \"cam\", which is in \"g\" too (SPEC §7.6)"
            ]
        );
        let round = with(json!([
            { "id": "g", "kind": "group", "children": ["h"] },
            { "id": "h", "kind": "group", "children": ["g"] }
        ]));
        assert_eq!(names(&round), ["groupCircle"]);
        let itself = with(json!([{ "id": "g", "kind": "group", "children": ["g"] }]));
        assert_eq!(names(&itself), ["groupCircle"]);
    }
}
