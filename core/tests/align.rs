//! Lining objects up and putting them on the ground (#1022, #1023).
use serde_json::{json, Value};
use sketchcraft::Engine;

fn ok(e: &mut Engine, c: Value) -> Value {
    let r = e.exec_json(&c.to_string());
    assert_eq!(r["ok"], true, "{c} -> {r}");
    r
}

fn refused(e: &mut Engine, c: Value) -> String {
    let r = e.exec_json(&c.to_string());
    assert_eq!(r["ok"], false, "{c} -> {r}");
    r["error"].as_str().unwrap().to_string()
}

/// A box standing on `at` (the middle of its foot).
fn block(e: &mut Engine, at: [f64; 3], size: [f64; 3]) -> u64 {
    ok(e, json!({"cmd": "shape", "shape": "box", "at": at, "width": size[0], "depth": size[1], "height": size[2]}))["group"].as_u64().unwrap()
}

fn span(e: &Engine, g: u64, axis: usize) -> (f64, f64) {
    let m = &e.model;
    let all = m.faces.values().filter(|f| f.group == Some(g as u32)).flat_map(|f| f.outer.iter()).map(|v| m.vertices[v].p[axis]);
    all.fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)))
}

fn near(a: (f64, f64), b: (f64, f64)) {
    assert!((a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9, "{a:?} is not {b:?}");
}

fn three(e: &mut Engine) -> [u64; 3] {
    [block(e, [0.0, 0.0, 0.0], [4.0, 4.0, 1.0]), block(e, [5.0, 1.0, 2.0], [2.0, 2.0, 2.0]), block(e, [12.0, 7.0, -3.0], [1.0, 1.0, 1.0])]
}

#[test]
fn objects_line_up_with_the_one_that_stays_put() {
    for (to, want) in [("low", [(-2.0, 0.0), (-2.0, -1.0)]), ("middle", [(-1.0, 1.0), (-0.5, 0.5)]), ("high", [(0.0, 2.0), (1.0, 2.0)])] {
        let mut e = Engine::new();
        let [a, b, c] = three(&mut e);
        let r = ok(&mut e, json!({"cmd": "align", "ids": [a, b, c], "axis": 0, "to": to, "stay": a}));
        assert_eq!(r["moved"], 2);
        near(span(&e, a, 0), (-2.0, 2.0));
        near(span(&e, b, 0), want[0]);
        near(span(&e, c, 0), want[1]);
        near(span(&e, b, 1), (0.0, 2.0)); // the other axes are left alone
        ok(&mut e, json!({"cmd": "undo"})); // one step
        near(span(&e, b, 0), (4.0, 6.0));
        near(span(&e, c, 0), (11.5, 12.5));
    }
}

#[test]
fn with_none_that_stays_they_line_up_with_the_outer_box() {
    let mut e = Engine::new();
    let [a, b, c] = three(&mut e);
    ok(&mut e, json!({"cmd": "align", "ids": [a, b, c], "axis": 2, "to": "high"}));
    for g in [a, b, c] {
        assert!((span(&e, g, 2).1 - 4.0).abs() < 1e-9);
    }
}

#[test]
fn three_are_spaced_evenly_and_the_ends_stay() {
    let mut e = Engine::new();
    let [a, b, c] = three(&mut e);
    ok(&mut e, json!({"cmd": "align", "ids": [c, a, b], "axis": 0, "to": "even"}));
    near(span(&e, a, 0), (-2.0, 2.0));
    near(span(&e, b, 0), (5.75, 7.75));
    near(span(&e, c, 0), (11.5, 12.5));
    assert!(refused(&mut e, json!({"cmd": "align", "ids": [a, b], "axis": 0, "to": "even"})).contains("three"));
}

#[test]
fn a_dry_run_says_where_things_go_and_moves_nothing() {
    let mut e = Engine::new();
    let [a, b, _] = three(&mut e);
    let r = ok(&mut e, json!({"cmd": "align", "ids": [a, b], "axis": 0, "to": "low", "stay": a, "dry_run": true}));
    assert_eq!(r["steps"], json!([{"id": b, "by": [-6.0, 0.0, 0.0]}]));
    near(span(&e, b, 0), (4.0, 6.0));
}

#[test]
fn things_drop_to_the_ground_each_or_together() {
    let mut e = Engine::new();
    let [a, b, c] = three(&mut e);
    ok(&mut e, json!({"cmd": "drop_to_ground", "ids": [a, b, c]}));
    for g in [a, b, c] {
        assert!(span(&e, g, 2).0.abs() < 1e-9);
    }
    assert_eq!(ok(&mut e, json!({"cmd": "drop_to_ground", "ids": [a, b, c]}))["unchanged"], true);
    ok(&mut e, json!({"cmd": "undo"}));
    ok(&mut e, json!({"cmd": "drop_to_ground", "ids": [a, b, c], "together": true}));
    near(span(&e, a, 2), (3.0, 4.0));
    near(span(&e, b, 2), (5.0, 7.0));
    near(span(&e, c, 2), (0.0, 1.0));
}

#[test]
fn locked_ones_stay_where_they_are() {
    let mut e = Engine::new();
    let [a, b, c] = three(&mut e);
    ok(&mut e, json!({"cmd": "lock", "ids": [b]}));
    assert!(refused(&mut e, json!({"cmd": "align", "ids": [a, b, c], "axis": 0, "to": "even"})).contains("locked"));
    let r = ok(&mut e, json!({"cmd": "align", "ids": [a, b, c], "axis": 0, "to": "low", "stay": a}));
    assert_eq!((r["moved"].as_u64(), &r["locked"]), (Some(1), &json!([b])));
    near(span(&e, b, 0), (4.0, 6.0));
    // a locked one can be what the others line up with
    ok(&mut e, json!({"cmd": "align", "ids": [a, b, c], "axis": 1, "to": "middle", "stay": b}));
    near(span(&e, a, 1), (-1.0, 3.0));
    assert!(refused(&mut e, json!({"cmd": "drop_to_ground", "ids": [a, b, c], "together": true})).contains("locked"));
}

#[test]
fn a_group_inside_a_picked_group_moves_once() {
    let mut e = Engine::new();
    let [a, b, c] = three(&mut e);
    let g = ok(&mut e, json!({"cmd": "group", "ids": [b, c]}))["group"].as_u64().unwrap();
    ok(&mut e, json!({"cmd": "drop_to_ground", "ids": [a, b, g]}));
    near(span(&e, c, 2), (0.0, 1.0));
    near(span(&e, b, 2), (5.0, 7.0));
}

#[test]
fn components_line_up_too_and_loose_faces_are_refused() {
    let mut e = Engine::new();
    let [a, b, _] = three(&mut e);
    let i = ok(&mut e, json!({"cmd": "make_component", "ids": [b], "name": "Post"}));
    let i = i["instance"].as_u64().unwrap_or_else(|| panic!("{i}"));
    let r = ok(&mut e, json!({"cmd": "align", "ids": [a, i], "axis": 0, "to": "high", "stay": a, "dry_run": true}));
    assert_eq!(r["steps"][0]["by"], json!([-4.0, 0.0, 0.0]));
    ok(&mut e, json!({"cmd": "drop_to_ground", "ids": [i]}));
    assert_eq!(ok(&mut e, json!({"cmd": "drop_to_ground", "ids": [i], "dry_run": true}))["moved"], 0);
    let f = *e.model.faces.keys().next().unwrap();
    assert!(refused(&mut e, json!({"cmd": "drop_to_ground", "ids": [f]})).contains("not a group"));
    assert!(refused(&mut e, json!({"cmd": "align", "ids": [a, i], "axis": 3, "to": "low"})).contains("axis"));
    assert!(refused(&mut e, json!({"cmd": "align", "ids": [a, i], "axis": 0, "to": "low", "stay": 9999})).contains("stays put"));
}
