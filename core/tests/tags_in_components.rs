//! Turning a tag off, on, or renaming it reaches the groups and placements inside components (#851).
use serde_json::{json, Value};
use sketchcraft::Engine;

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{r}");
    r
}

/// A component of two boxes, one of them a placement tagged Lid (Make Component keeps placements, not groups; tagged
/// groups come in with imports: see dxf_blocks).
fn boxes(e: &mut Engine) -> u64 {
    let mut groups = vec![];
    for x in [0.0, 2.0] {
        let r = run(e, json!({"cmd": "rect", "from": [x, 0, 0], "to": [x + 1.0, 1, 0]}));
        run(e, json!({"cmd": "pushpull", "face": r["face"], "distance": 1}));
        let faces: Vec<u32> = e.model.faces.iter().filter(|(_, f)| f.group.is_none()).map(|(k, _)| *k).collect();
        groups.push(run(e, json!({"cmd": "group", "ids": faces, "name": "Box"}))["group"].clone());
    }
    groups[1] = run(e, json!({"cmd": "make_component", "ids": [groups[1]], "name": "Lid"}))["instance"].clone();
    run(e, json!({"cmd": "tag", "ids": [groups[1]], "tag": "Lid"}));
    let r = run(e, json!({"cmd": "make_component", "ids": groups, "name": "Pair"}));
    r["instance"].as_u64().unwrap_or_else(|| panic!("{r}"))
}

#[test]
fn a_tag_turned_off_hides_what_carries_it_in_every_component() {
    let mut e = Engine::new();
    let one = boxes(&mut e);
    let whole = (e.model.world_faces().len(), e.model.world_edges().len());
    assert_eq!(whole, (12, 24));
    // and one level deeper
    run(&mut e, json!({"cmd": "make_component", "ids": [one], "name": "Outer"}));
    assert_eq!(e.model.world_faces().len(), 12);
    run(&mut e, json!({"cmd": "tag_visible", "tag": "Lid", "visible": false}));
    assert_eq!((e.model.world_faces().len(), e.model.world_edges().len()), (6, 12));
    assert!(e.model.world_bounds().unwrap().1.x < 1.0 + 1e-9);
    // a new name still turns it on and off
    run(&mut e, json!({"cmd": "rename_tag", "tag": "Lid", "to": "Cover"}));
    assert_eq!(e.model.world_faces().len(), 6);
    run(&mut e, json!({"cmd": "tag_visible", "tag": "Cover", "visible": true}));
    assert_eq!((e.model.world_faces().len(), e.model.world_edges().len()), whole);
    run(&mut e, json!({"cmd": "undo"}));
    assert_eq!(e.model.world_faces().len(), 6);
}

#[test]
fn hiding_a_part_does_not_stretch_a_sized_component() {
    let mut e = Engine::new();
    let i = boxes(&mut e);
    run(&mut e, json!({"cmd": "set_attrs", "id": i, "attrs": {"lenx": "6"}}));
    let left = |e: &Engine| { let f = e.model.world_faces(); let x = |p: fn(f64, f64) -> f64, s: f64| f.iter().filter(|f| f.outer.iter().all(|p| p.x < 2.5)).flat_map(|f| &f.outer).fold(s, |a, q| p(a, q.x)); x(f64::max, f64::MIN) - x(f64::min, f64::MAX) };
    let before = left(&e);
    assert!((before - 2.0).abs() < 1e-6, "3 m made 6 m: a 1 m box is 2 m, not {before}");
    run(&mut e, json!({"cmd": "tag_visible", "tag": "Lid", "visible": false}));
    assert_eq!(e.model.world_faces().len(), 6);
    assert!((left(&e) - before).abs() < 1e-9, "{}", left(&e));
}
