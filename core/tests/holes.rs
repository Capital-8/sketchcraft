//! Holes (#1021): solids that cut, and a cut group that gives its shapes back.

use serde_json::{json, Value};
use sketchcraft::Engine;
use std::f64::consts::PI;

fn ok(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{v} -> {r}");
    r
}

fn fails(e: &mut Engine, v: Value) -> String {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], false, "{v} should fail -> {r}");
    r["error"].as_str().unwrap_or_default().to_string()
}

fn shape(e: &mut Engine, kind: &str, at: [f64; 3], w: f64, d: f64, h: f64, hole: bool) -> u64 {
    ok(e, json!({"cmd": "shape", "shape": kind, "at": at, "width": w, "depth": d, "height": h, "hole": hole}))["group"].as_u64().unwrap()
}

/// The volume of a closed group in cubic centimetres.
fn cc(e: &mut Engine, g: u64) -> f64 {
    let r = ok(e, json!({"cmd": "volume", "id": g}));
    assert_eq!(r["solid"], true, "{g} is closed");
    r["volume"].as_f64().unwrap() * 1e6
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < b.abs() * 0.005
}

fn reach(e: &Engine, g: u64) -> [[f64; 2]; 3] {
    [0, 1, 2].map(|k| e.model.vertices.values().filter(|v| v.group == Some(g as u32)).map(|v| v.p[k]).fold([f64::MAX, f64::MIN], |[a, b], x| [a.min(x), b.max(x)]))
}

/// A 60 × 40 × 8 mm plate with a 16 mm hole standing through it.
fn plate(e: &mut Engine) -> (u64, u64) {
    (shape(e, "box", [0.0, 0.0, 0.0], 0.06, 0.04, 0.008, false), shape(e, "cylinder", [0.014, 0.0, -0.003], 0.016, 0.0, 0.014, true))
}

const PLATE: f64 = 6.0 * 4.0 * 0.8;
const BORE: f64 = PI * 0.8 * 0.8 * 0.8;

fn stl(e: &mut Engine, only: Vec<u64>) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("sc-holes-{}-{:?}.stl", std::process::id(), std::thread::current().id()));
    ok(e, json!({"cmd": "export_stl", "path": path.to_string_lossy(), "only": only}));
    let b = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).ok();
    b
}

#[test]
fn grouping_cuts_the_hole_and_ungrouping_gives_the_shapes_back() {
    let mut e = Engine::new();
    let (a, b) = plate(&mut e);
    let r = ok(&mut e, json!({"cmd": "cut_holes", "ids": [b, a]}));
    let g = r["group"].as_u64().unwrap();
    assert_eq!(r["shapes"], 2);
    assert_eq!(e.model.groups.len(), 1);
    assert_eq!(e.model.groups[&(g as u32)].name, "Box");
    let v = cc(&mut e, g);
    assert!(close(v, PLATE - BORE), "{v}");
    let back = ok(&mut e, json!({"cmd": "ungroup", "id": g}));
    let ids: Vec<u64> = back["groups"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
    assert_eq!(ids.len(), 2);
    assert!(close(cc(&mut e, ids[0]), PLATE));
    assert!(!e.model.groups[&(ids[0] as u32)].hole && e.model.groups[&(ids[1] as u32)].hole);
    // each still has its own sizes: make the hole wider and cut again
    ok(&mut e, json!({"cmd": "rebuild", "group": ids[1], "set": {"width": 0.02}}));
    let g = ok(&mut e, json!({"cmd": "cut_holes", "ids": ids}))["group"].as_u64().unwrap();
    let v = cc(&mut e, g);
    assert!(close(v, PLATE - PI * 0.8), "{v}");
}

#[test]
fn a_hole_alone_finds_the_one_solid_it_goes_into() {
    let mut e = Engine::new();
    let (a, b) = plate(&mut e);
    shape(&mut e, "box", [1.0, 0.0, 0.0], 0.02, 0.02, 0.02, false);
    let g = ok(&mut e, json!({"cmd": "cut_holes", "ids": [b]}))["group"].as_u64().unwrap();
    assert!(!e.model.groups.contains_key(&(a as u32)));
    assert!(close(cc(&mut e, g), PLATE - BORE));
    assert_eq!(e.model.groups.len(), 2, "the far box is left alone");
    // two in its way: it doesn't guess
    let mut e = Engine::new();
    let (_, b) = plate(&mut e);
    shape(&mut e, "box", [0.014, 0.0, 0.0], 0.02, 0.02, 0.02, false);
    assert!(fails(&mut e, json!({"cmd": "cut_holes", "ids": [b]})).contains("2 solids"));
}

#[test]
fn several_solids_are_joined_and_flush_holes_cut_clean() {
    let mut e = Engine::new();
    let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 0.04, 0.04, 0.01, false);
    // standing on the first
    let b = shape(&mut e, "cylinder", [0.0, 0.0, 0.01], 0.03, 0.0, 0.02, false);
    // from the ground to the very top, its ends in the same planes as theirs
    let h = shape(&mut e, "cylinder", [0.0, 0.0, 0.0], 0.01, 0.0, 0.03, true);
    let g = ok(&mut e, json!({"cmd": "cut_holes", "ids": [a, b, h], "name": "Bush"}))["group"].as_u64().unwrap();
    let v = cc(&mut e, g);
    let want = 16.0 + PI * 1.5 * 1.5 * 2.0 - PI * 0.25 * 3.0;
    assert!(close(v, want), "{v} of {want}");
    assert_eq!(e.model.groups[&(g as u32)].name, "Bush");
}

#[test]
fn a_hole_put_into_a_face_cuts_from_that_face() {
    // the way the app places one on a face: pointing into it, its end in the face's own plane
    for kind in ["box", "cylinder", "cone", "pyramid", "wedge", "sphere", "half_sphere", "tube"] {
        let mut e = Engine::new();
        let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 0.06, 0.06, 0.04, false);
        let h = ok(&mut e, json!({"cmd": "shape", "shape": kind, "at": [0.003, 0.002, 0.04], "normal": [0, 0, -1], "width": 0.02, "hole": true}))["group"].as_u64().unwrap();
        let bite = cc(&mut e, h);
        let g = ok(&mut e, json!({"cmd": "cut_holes", "ids": [a, h]}))["group"].as_u64().unwrap();
        let v = cc(&mut e, g);
        assert!((v - (144.0 - bite)).abs() < 0.02, "{kind}: {v} of {}", 144.0 - bite);
    }
}

#[test]
fn exports_and_checks_never_see_a_hole() {
    let mut e = Engine::new();
    let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 0.06, 0.04, 0.008, false);
    let plain = stl(&mut e, vec![]);
    let b = shape(&mut e, "cylinder", [0.2, 0.0, 0.0], 0.016, 0.0, 0.014, true);
    assert_eq!(stl(&mut e, vec![]), plain, "the hole is not in the file");
    assert_eq!(e.model.groups.len(), 2, "and is still in the model");
    ok(&mut e, json!({"cmd": "print_check"}));
    ok(&mut e, json!({"cmd": "hole", "ids": [b], "on": false}));
    assert!(stl(&mut e, vec![]).len() > plain.len(), "a solid again");
    // only holes to export: refused, and the model is whole
    ok(&mut e, json!({"cmd": "hole", "ids": [a, b]}));
    assert_eq!(e.model.groups.len(), 2);
    let (scene, _) = sketchcraft::scene::build_parts(&e.model, None);
    assert!(scene["groups"].as_array().unwrap().iter().all(|g| g["hole"] == true));
}

#[test]
fn a_cut_group_can_be_moved_turned_scaled_mirrored_and_copied_and_still_come_apart() {
    let mut e = Engine::new();
    let (a, b) = plate(&mut e);
    let g = ok(&mut e, json!({"cmd": "cut_holes", "ids": [a, b]}))["group"].as_u64().unwrap();
    ok(&mut e, json!({"cmd": "move", "ids": [g], "by": [0.13, 0.27, 0.05]}));
    ok(&mut e, json!({"cmd": "rotate", "ids": [g], "center": [0.1, 0, 0], "axis": [1, 0, 0], "angle": 37}));
    ok(&mut e, json!({"cmd": "scale", "ids": [g], "center": [0, 0, 0], "factor": [-2, 1, 1]}));
    let c = ok(&mut e, json!({"cmd": "copy", "group": g, "by": [0, 1, 0]}))["group"].as_u64().unwrap();
    for (g, y) in [(g, 0.0), (c, 1.0)] {
        assert!(close(cc(&mut e, g), 2.0 * (PLATE - BORE)));
        let at = reach(&e, g);
        let back = ok(&mut e, json!({"cmd": "ungroup", "id": g}))["groups"].clone();
        let ids: Vec<u64> = back.as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
        assert!(close(cc(&mut e, ids[0]), 2.0 * PLATE), "copy at {y}");
        let now = reach(&e, ids[0]);
        for k in 0..3 {
            assert!((at[k][0] - now[k][0]).abs() < 1e-9 && (at[k][1] - now[k][1]).abs() < 1e-9, "it stands where the group stood: {at:?} {now:?}");
        }
        let again = ok(&mut e, json!({"cmd": "cut_holes", "ids": ids}))["group"].as_u64().unwrap();
        assert!(close(cc(&mut e, again), 2.0 * (PLATE - BORE)));
    }
}

#[test]
fn a_cut_group_can_be_cut_again_and_comes_apart_a_step_at_a_time() {
    let mut e = Engine::new();
    let (a, b) = plate(&mut e);
    let one = ok(&mut e, json!({"cmd": "cut_holes", "ids": [a, b]}))["group"].as_u64().unwrap();
    let c = shape(&mut e, "box", [-0.015, 0.0, -0.002], 0.01, 0.01, 0.02, true);
    let two = ok(&mut e, json!({"cmd": "cut_holes", "ids": [one, c]}))["group"].as_u64().unwrap();
    assert!(close(cc(&mut e, two), PLATE - BORE - 0.8));
    ok(&mut e, json!({"cmd": "move", "ids": [two], "by": [0, 0, 1]}));
    let ids = ok(&mut e, json!({"cmd": "ungroup", "id": two}))["groups"].clone();
    let first = ids[0].as_u64().unwrap();
    assert!(close(cc(&mut e, first), PLATE - BORE));
    let ids = ok(&mut e, json!({"cmd": "ungroup", "id": first}))["groups"].clone();
    let z = reach(&e, ids[0].as_u64().unwrap())[2];
    assert!((z[0] - 1.0).abs() < 1e-9, "the inner step followed the move: {z:?}");
}

#[test]
fn undo_and_paint_and_hand_edits() {
    let mut e = Engine::new();
    let (a, b) = plate(&mut e);
    let faces: Vec<u32> = e.model.faces.iter().filter(|(_, f)| f.group == Some(a as u32)).map(|(&k, _)| k).collect();
    ok(&mut e, json!({"cmd": "paint", "ids": faces, "color": [1, 0, 0]}));
    let g = ok(&mut e, json!({"cmd": "cut_holes", "ids": [a, b]}))["group"].as_u64().unwrap();
    ok(&mut e, json!({"cmd": "undo"}));
    assert!(e.model.groups[&(b as u32)].hole && e.model.groups.len() == 2);
    ok(&mut e, json!({"cmd": "redo"}));
    // reshaped by hand: its shapes would undo that, so an ordinary ungroup keeps what is there
    let top = *e.model.faces.keys().find(|&&f| e.model.normal(f).z > 0.9).unwrap();
    ok(&mut e, json!({"cmd": "pushpull", "face": top, "distance": 0.01}));
    let n = e.model.faces.len();
    let r = ok(&mut e, json!({"cmd": "ungroup", "id": g}));
    assert_eq!(r["edited"], true);
    assert_eq!((e.model.groups.len(), e.model.faces.len()), (0, n));
    ok(&mut e, json!({"cmd": "undo"}));
    ok(&mut e, json!({"cmd": "undo"}));
    let back = ok(&mut e, json!({"cmd": "ungroup", "id": g}))["groups"].clone();
    let first = back[0].as_u64().unwrap() as u32;
    assert!(e.model.faces.values().filter(|f| f.group == Some(first)).all(|f| f.material.is_some()), "the paint came back too");
}

#[test]
fn what_cannot_be_cut_is_refused_and_changes_nothing() {
    let mut e = Engine::new();
    let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 0.02, 0.02, 0.02, false);
    let far = shape(&mut e, "box", [1.0, 0.0, 0.0], 0.01, 0.01, 0.01, true);
    let big = shape(&mut e, "box", [0.0, 0.0, -0.01], 0.1, 0.1, 0.1, true);
    let before = serde_json::to_string(&e.model.groups).unwrap();
    let n = (e.model.faces.len(), e.model.vertices.len(), e.model.edges.len());
    for (ids, says) in [(vec![a], "none of those is a hole"), (vec![a, far], "nothing to cut"), (vec![far], "doesn't go into"), (vec![a, big], "nothing would be left"), (vec![a, 9999], "not a group")] {
        let why = fails(&mut e, json!({"cmd": "cut_holes", "ids": ids}));
        assert!(why.contains(says), "{ids:?}: {why}");
        assert_eq!(serde_json::to_string(&e.model.groups).unwrap(), before);
        assert_eq!((e.model.faces.len(), e.model.vertices.len(), e.model.edges.len()), n);
    }
    let f = ok(&mut e, json!({"cmd": "rect", "from": [5, 5, 0], "to": [6, 6, 0]}))["face"].clone();
    let flat = ok(&mut e, json!({"cmd": "group", "ids": [f]}))["group"].clone();
    assert!(fails(&mut e, json!({"cmd": "hole", "ids": [flat]})).contains("isn't a solid"));
    assert!(fails(&mut e, json!({"cmd": "make_component", "ids": [far], "name": "x"})).contains("hole"));
}

#[test]
fn it_survives_saving_an_older_version_shows_the_cut_and_a_damaged_memory_is_dropped() {
    let dir = std::env::temp_dir().join(format!("sc-holes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.sketchcraft").to_string_lossy().to_string();
    let mut e = Engine::new();
    let (a, b) = plate(&mut e);
    shape(&mut e, "cone", [0.3, 0.0, 0.0], 0.02, 0.0, 0.02, true);
    let g = ok(&mut e, json!({"cmd": "cut_holes", "ids": [a, b]}))["group"].as_u64().unwrap();
    ok(&mut e, json!({"cmd": "move", "ids": [g], "by": [0.5, 0, 0]}));
    ok(&mut e, json!({"cmd": "save", "path": path}));
    let mut e = Engine::new();
    ok(&mut e, json!({"cmd": "open", "path": path}));
    assert_eq!(e.model.groups.values().filter(|g| g.hole).count(), 1);
    let back = ok(&mut e, json!({"cmd": "ungroup", "id": g}))["groups"].clone();
    assert!(close(cc(&mut e, back[0].as_u64().unwrap()), PLATE));
    ok(&mut e, json!({"cmd": "undo"}));
    // the group as a file holds it, changed the ways a bad file might be
    let good = serde_json::to_value(&e.model.groups[&(g as u32)]).unwrap();
    let read = |v: &Value| serde_json::from_value::<sketchcraft::model::Group>(v.clone()).unwrap();
    assert!(read(&good).kept.is_some());
    let mut bad: Vec<Value> = vec![];
    for (path, v) in [
        ("/kept/shapes/faces/0/outer/0", json!(4_000_000)),
        ("/kept/shapes/faces/0/group", json!(77)),
        ("/kept/shapes/edges/0/a", json!(4_000_000)),
        ("/kept/shapes/points/0/1", json!(9)),
        ("/kept/shapes/points/0/0/0", json!(1e300)),
        ("/kept/shapes/groups", json!([])),
        ("/kept/frame/0", json!(0.0)),
        ("/kept/frame/3", json!(1.0)),
        ("/kept", json!("nonsense")),
    ] {
        let mut x = good.clone();
        *x.pointer_mut(path).unwrap_or_else(|| panic!("{path}")) = v;
        bad.push(x);
    }
    for x in &bad {
        let r = read(x);
        assert!(r.kept.is_none() && r.name == "Box");
    }
    std::fs::remove_dir_all(dir).ok();
}

/// Every shape cut by every other, 8 mm across: the thin pieces a round cutter leaves are smaller there than the solid
/// tools' own tolerances, and used to leave gaps.
#[test]
fn any_small_shape_cuts_any_other_clean() {
    let kinds = ["box", "cylinder", "cone", "pyramid", "wedge", "sphere", "half_sphere", "tube"];
    for a in kinds {
        for b in kinds {
            for (at, normal, turn) in [([0.0006, 0.0004, 0.008], [0, 0, -1], 0.0), ([0.00022, 0.0, 0.0026], [1, 0, 1], 33.0)] {
                let mut e = Engine::new();
                let s = shape(&mut e, a, [0.0; 3], 0.008, 0.008, 0.008, false);
                let h = ok(&mut e, json!({"cmd": "shape", "shape": b, "at": at, "normal": normal, "turn": turn, "width": 0.0034, "height": 0.01, "hole": true}))["group"].clone();
                let r = e.exec_json(&json!({"cmd": "cut_holes", "ids": [s, h]}).to_string());
                if r["ok"] == true {
                    assert!(cc(&mut e, r["group"].as_u64().unwrap()) > 0.0);
                } else {
                    // (a cutter that starts above a cone's tip or a dome misses it)
                    assert!(r["error"].as_str().unwrap().contains("nothing to cut"), "{a} by {b}: {r}");
                }
            }
        }
    }
}

#[test]
fn drawings_sections_and_lists_leave_a_hole_out() {
    let made = |hole: bool| {
        let mut e = Engine::new();
        shape(&mut e, "box", [0.0, 0.0, 0.0], 0.6, 0.4, 0.08, false);
        // (the sheet first: its views are framed around what is there)
        ok(&mut e, json!({"cmd": "sheets", "pages": [{"title": "A", "viewports": [{"view": "top"}, {"view": "iso"}]}]}));
        let sheet = *e.model.sheets.keys().next().unwrap();
        if hole {
            shape(&mut e, "cylinder", [0.0, 0.0, 0.0], 0.16, 0.0, 0.14, true);
        }
        // the kept drawing, the one an export would print
        let page = e.sheet_page(sheet).unwrap();
        assert!(page.items == e.sheet_page_fresh(sheet).unwrap().items);
        let cut = ok(&mut e, json!({"cmd": "section", "origin": [0, 0, 0.04], "normal": [0, 0, 1]}));
        let rows = ok(&mut e, json!({"cmd": "report"}))["rows"].as_array().unwrap().len();
        assert_eq!(e.model.groups.len(), if hole { 2 } else { 1 }, "the model keeps it");
        (page.items, cut, rows)
    };
    let (plain, with) = (made(false), made(true));
    assert!(plain.0 == with.0, "the sheet shows the hole");
    assert!(plain.1["fill"].as_array().is_some_and(|f| !f.is_empty()));
    assert_eq!(plain.1["fill"], with.1["fill"]);
    assert_eq!(plain.2, with.2);
}

#[test]
fn a_hole_in_a_component_is_left_out_too() {
    let mut e = Engine::new();
    let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 0.06, 0.04, 0.008, false);
    let c = ok(&mut e, json!({"cmd": "make_component", "ids": [a], "name": "Plate"}))["instance"].clone();
    let plain = stl(&mut e, vec![]);
    ok(&mut e, json!({"cmd": "edit", "id": c}));
    shape(&mut e, "cylinder", [0.0, 0.0, 0.0], 0.016, 0.0, 0.014, true);
    ok(&mut e, json!({"cmd": "close"}));
    assert!(e.model.definitions.values().any(|d| d.model.groups.values().any(|g| g.hole)));
    assert_eq!(stl(&mut e, vec![]), plain);
    let r = ok(&mut e, json!({"cmd": "report"}));
    assert_eq!(r["holes_left_out"], 1, "and says so");
    let c = *e.model.instances.keys().next().unwrap();
    assert_eq!(ok(&mut e, json!({"cmd": "community_preview", "ids": [c]}))["holes_left_out"], 1);
    assert!(e.model.definitions.values().any(|d| d.model.groups.values().any(|g| g.hole)), "the model keeps it");
}

#[test]
fn a_damaged_file_whose_shapes_share_corners_is_no_crash() {
    let mut e = Engine::new();
    let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 0.06, 0.04, 0.008, false) as u32;
    let b = shape(&mut e, "box", [0.0, 0.0, 0.0], 0.01, 0.01, 0.02, true) as u32;
    // the plate's faces now stand on the hole's corners
    for v in e.model.vertices.values_mut().filter(|v| v.group == Some(a)) {
        v.group = Some(b);
    }
    stl(&mut e, vec![]);
    assert!(e.model.without_holes().unwrap().vertices.values().all(|v| v.group != Some(b)));
    ok(&mut e, json!({"cmd": "quantities"}));
    let r = e.exec_json(&json!({"cmd": "cut_holes", "ids": [a, b]}).to_string());
    assert!(!r["error"].as_str().unwrap_or_default().contains("bug"), "{r}");
}

#[test]
fn a_plate_with_many_round_holes_is_cut() {
    let mut e = Engine::new();
    let mut ids = vec![shape(&mut e, "box", [0.0, 0.0, 0.0], 0.06, 0.05, 0.004, false)];
    for i in 0..20 {
        let at = [-0.024 + 0.012 * (i % 5) as f64, -0.018 + 0.012 * (i / 5) as f64, -0.001];
        ids.push(ok(&mut e, json!({"cmd": "shape", "shape": "cylinder", "at": at, "width": 0.006, "height": 0.006, "sides": 128, "hole": true}))["group"].as_u64().unwrap());
    }
    ok(&mut e, json!({"cmd": "cut_holes", "ids": ids}));
}

#[test]
fn what_is_shared_is_what_was_looked_at() {
    let mut e = Engine::new();
    let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 0.06, 0.04, 0.008, false) as u32;
    let b = shape(&mut e, "cylinder", [0.0, 0.0, 0.0], 0.016, 0.0, 0.014, true) as u32;
    let send = |e: &Engine, ids: &[u32]| sketchcraft::community::submission(&e.model, ids, "Plate", "", "Pat", sketchcraft::community::CONSENT);
    for ids in [vec![], vec![a], vec![a, b]] {
        let look = ok(&mut e, json!({"cmd": "community_preview", "ids": ids}));
        let sent = send(&e, &ids).unwrap();
        assert_eq!((&look["sha256"], &sent["faces"]), (&sent["sha256"], &json!(6)), "{ids:?}");
    }
    assert!(send(&e, &[b]).unwrap_err().to_string().contains("only holes"));
}

#[test]
fn a_cut_part_has_no_needless_points() {
    let mut e = Engine::new();
    let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 2.0, 1.3, 0.16, false);
    let b = shape(&mut e, "box", [0.0, 0.57, 0.16], 2.0, 0.16, 1.1, false);
    let mut ids = vec![a, b];
    for x in [-0.65, 0.65] {
        ids.push(ok(&mut e, json!({"cmd": "shape", "shape": "cylinder", "at": [x, -0.25, -0.1], "width": 0.34, "height": 0.36, "sides": 64, "hole": true}))["group"].as_u64().unwrap());
    }
    ok(&mut e, json!({"cmd": "cut_holes", "ids": ids}));
    // an L with two round holes: 12 corners and 4 rings of 64; 18 straight edges, the rings, and the lines down the walls
    assert_eq!(e.model.vertices.len(), 12 + 4 * 64);
    assert_eq!(e.model.edges.len(), 18 + 4 * 64 + 2 * 64);
    assert_eq!(e.model.faces.len(), 8 + 2 * 64);
}

#[test]
fn a_cavity_that_touches_a_face_is_still_a_solid() {
    let mut e = Engine::new();
    let a = shape(&mut e, "box", [0.0, 0.0, 0.0], 40.0, 40.0, 20.0, false);
    let h = ok(&mut e, json!({"cmd": "shape", "shape": "sphere", "at": [-15, 15, 0], "width": 3, "height": 10, "sides": 8, "hole": true}))["group"].clone();
    ok(&mut e, json!({"cmd": "cut_holes", "ids": [a, h]}));
    let r = ok(&mut e, json!({"cmd": "check_solid"}));
    assert_eq!(r["solid"], true, "{r}");
    // and a small box turned inside out beside a tall one is still found, though it stands within the bounds of both
    let mut e = Engine::new();
    ok(&mut e, json!({"cmd": "begin_group", "name": "L"}));
    ok(&mut e, json!({"cmd": "polygon", "points": [[0, 0, 0], [4, 0, 0], [4, 1, 0], [1, 1, 0], [1, 4, 0], [0, 4, 0]]}));
    let f = *e.model.faces.keys().next().unwrap();
    ok(&mut e, json!({"cmd": "pushpull", "face": f, "distance": 3}));
    let before: std::collections::BTreeSet<u32> = e.model.faces.keys().copied().collect();
    ok(&mut e, json!({"cmd": "polygon", "points": [[2, 2, 0], [3, 2, 0], [3, 3, 0], [2, 3, 0]]}));
    let f = *e.model.faces.keys().find(|k| !before.contains(k)).unwrap();
    ok(&mut e, json!({"cmd": "pushpull", "face": f, "distance": 1}));
    ok(&mut e, json!({"cmd": "end_group"}));
    assert_eq!(ok(&mut e, json!({"cmd": "check_solid"}))["solid"], true);
    let small: Vec<u32> = e.model.faces.keys().copied().filter(|k| !before.contains(k)).collect();
    ok(&mut e, json!({"cmd": "reverse", "ids": small}));
    assert_eq!(ok(&mut e, json!({"cmd": "check_solid"}))["inward_shells"].as_array().unwrap().len(), 1);
}

/// Copy every face of `of` into the same group, moved by `by`, inside out if `flip`.
fn copy_shell(e: &mut Engine, of: &[u32], by: [f64; 3], flip: bool) {
    let mut to = std::collections::BTreeMap::new();
    let m = &mut e.model;
    let mut next = *m.faces.keys().chain(m.edges.keys()).chain(m.vertices.keys()).max().unwrap() + 1_000;
    let mut id = || {
        next += 1;
        next
    };
    for f in of {
        let mut f = m.faces[f].clone();
        for v in f.outer.iter_mut().chain(f.holes.iter_mut().flatten()) {
            *v = *to.entry(*v).or_insert_with(|| {
                let mut w = m.vertices[v].clone();
                w.p += glam::DVec3::from(by);
                let k = id();
                m.vertices.insert(k, w);
                k
            });
        }
        if flip {
            f.outer.reverse();
            f.holes.iter_mut().for_each(|h| h.reverse());
        }
        m.faces.insert(id(), f);
    }
}

#[test]
fn a_shell_and_its_inside_out_copy_are_no_solid() {
    let mut e = Engine::new();
    shape(&mut e, "box", [0.0, 0.0, 0.0], 2.0, 2.0, 2.0, false);
    let all: Vec<u32> = e.model.faces.keys().copied().collect();
    copy_shell(&mut e, &all, [0.0; 3], true);
    let r = ok(&mut e, json!({"cmd": "check_solid"}));
    assert_eq!((r["solid"].as_bool(), r["inward_shells"].as_array().unwrap().len()), (Some(false), 1), "{r}");
}

#[test]
fn a_face_without_corners_is_no_crash() {
    for cmd in ["check_solid", "print_check", "fix_model"] {
        let mut e = Engine::new();
        shape(&mut e, "box", [0.0, 0.0, 0.0], 2.0, 2.0, 2.0, false);
        let mut f = e.model.faces.values().next().unwrap().clone();
        f.outer.clear();
        e.model.faces.insert(90_000, f);
        ok(&mut e, json!({"cmd": cmd}));
    }
}

#[test]
fn out_of_time_the_solid_check_never_says_solid_and_a_fix_changes_nothing() {
    let mut e = Engine::new();
    shape(&mut e, "box", [0.0, 0.0, 0.0], 2.0, 2.0, 2.0, false);
    let f = *e.model.faces.keys().next().unwrap();
    ok(&mut e, json!({"cmd": "reverse", "ids": [f]}));
    let was = e.model.faces.clone();
    e.model.deadline = Some(std::time::Instant::now());
    assert!(!e.model.solid_check(&sketchcraft::fix::FixScope::all()).solid);
    e.model.fix_model(&sketchcraft::fix::FixScope::all(), &Default::default());
    assert_eq!(e.model.faces, was);
}
