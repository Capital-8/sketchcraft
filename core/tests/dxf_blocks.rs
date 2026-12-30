//! Blocks in a DXF come in as components when they are parts (a door, a chair), and stay loose when they are the drawing
//! itself (walls, a whole plan) (#851).
use glam::DVec3;
use serde_json::{json, Value};
use sketchcraft::Engine;

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{r}");
    r
}

/// A drawing in meters, from (block name, base, entities) and the entities of the drawing.
fn dxf(blocks: &[(&str, [f64; 2], &str)], ents: &str) -> String {
    let mut s = String::from("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n");
    for (name, b, e) in blocks {
        s += &format!("0\nBLOCK\n8\n0\n2\n{name}\n10\n{}\n20\n{}\n30\n0\n{e}0\nENDBLK\n", b[0], b[1]);
    }
    s + "0\nENDSEC\n0\nSECTION\n2\nENTITIES\n" + ents + "0\nENDSEC\n0\nEOF\n"
}

fn line(layer: &str, a: [f64; 2], b: [f64; 2]) -> String {
    format!("0\nLINE\n8\n{layer}\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n", a[0], a[1], b[0], b[1])
}

fn rect(layer: &str, a: [f64; 2], b: [f64; 2]) -> String {
    format!("0\nLWPOLYLINE\n8\n{layer}\n90\n4\n70\n1\n10\n{}\n20\n{}\n10\n{}\n20\n{}\n10\n{}\n20\n{}\n10\n{}\n20\n{}\n", a[0], a[1], b[0], a[1], b[0], b[1], a[0], b[1])
}

fn insert(layer: &str, block: &str, at: [f64; 2], more: &str) -> String {
    format!("0\nINSERT\n8\n{layer}\n2\n{block}\n10\n{}\n20\n{}\n{more}", at[0], at[1])
}

fn import(text: &str) -> (Engine, Value) {
    let mut e = Engine::new();
    let r = run(&mut e, json!({"cmd": "import_dxf", "text": text}));
    (e, r)
}

/// Every drawn line's ends, rounded, in order: the same for loose lines and for components.
fn drawn(e: &Engine) -> Vec<[[i64; 3]; 2]> {
    let q = |p: DVec3| (p * 1e5).round().to_array().map(|x| x as i64);
    let mut v: Vec<_> = e.model.world_edges().iter().map(|w| { let (a, b) = (q(w.a), q(w.b)); [a.min(b), a.max(b)] }).collect();
    v.sort();
    v
}

#[test]
fn a_repeated_block_is_one_component_where_each_copy_was() {
    let chair = rect("0", [1.0, 1.0], [1.5, 1.4]) + &line("0", [1.0, 1.0], [1.2, 0.7]); // (crossing nothing: loose lines are split where they cross)
    let at = [
        ([4.0, 2.0], "50\n30\n"),
        ([6.0, 2.0], "41\n-1\n50\n75\n"),
        ([8.0, 2.0], "41\n2\n42\n0.5\n43\n1\n"),
        ([9.0, 5.0], "210\n0\n220\n0\n230\n-1\n"),
        ([1.0, 8.0], "70\n3\n71\n2\n44\n1\n45\n2\n50\n10\n"),
    ];
    let ents: String = at.iter().map(|(p, more)| insert("Furniture", "Chair", *p, more)).collect();
    let (e, r) = import(&dxf(&[("Chair", [1.0, 1.0], &chair)], &ents));
    assert_eq!((r["components"].as_u64(), r["placements"].as_u64(), r["layers"].as_u64()), (Some(1), Some(10), Some(1)), "{r}");
    let (g, group) = e.model.groups.iter().find(|(_, g)| g.name == "Furniture").unwrap();
    assert_eq!(group.tag.as_deref(), Some("Furniture"));
    assert!(e.model.instances.values().all(|i| i.parent == Some(*g) && i.name == "Chair" && i.tag == group.tag));
    assert!(e.model.edges.is_empty(), "nothing is drawn twice");
    // the same drawing with the chair on a wall layer stays loose: the lines are in the same places
    let walls = ents.replace("Furniture", "Walls");
    let (loose, r) = import(&dxf(&[("Chair", [1.0, 1.0], &chair)], &walls));
    assert_eq!(r["components"], 0, "{r}");
    assert_eq!(drawn(&e), drawn(&loose));
    assert_eq!(drawn(&e).len(), 50);
}

#[test]
fn a_block_drawn_in_other_units_keeps_round_curves() {
    // a unit circle, placed 1 mm wide and 2 m wide
    let c = "0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n1\n";
    let (e, r) = import(&dxf(&[("Dot", [0.0, 0.0], c)], &(insert("A", "Dot", [0.0, 0.0], "41\n0.001\n42\n0.001\n43\n0.001\n") + &insert("A", "Dot", [5.0, 0.0], "41\n2\n42\n2\n43\n2\n"))));
    assert_eq!((r["components"].as_u64(), r["placements"].as_u64()), (Some(2), Some(2)), "each size has curves fine enough: {r}");
    let big: Vec<_> = e.model.world_edges().into_iter().filter(|w| w.a.x > 1.0).collect();
    assert!(big.len() > 40, "{}", big.len());
    assert!(big.iter().all(|w| ((w.a - DVec3::new(5.0, 0.0, 0.0)).length() - 2.0).abs() < 1e-6));
}

#[test]
fn the_drawing_itself_stays_loose() {
    let many = |layer: &str, b: &str| insert(layer, b, [0.0, 0.0], "") + &insert(layer, b, [40.0, 0.0], "");
    let small = rect("0", [0.0, 0.0], [1.0, 1.0]);
    let hatch = "0\nHATCH\n8\n0\n10\n0\n20\n0\n30\n0\n2\nSOLID\n70\n1\n91\n1\n92\n2\n72\n0\n73\n1\n93\n4\n10\n0\n20\n0\n10\n1\n20\n0\n10\n1\n20\n1\n10\n0\n20\n1\n";
    let flat = "0\n3DFACE\n8\n0\n10\n0\n20\n0\n11\n1\n21\n0\n12\n1\n22\n1\n13\n0\n23\n1\n";
    for (why, block, ents) in [
        ("on a wall layer", small.clone(), many("A-WALL", "B")),
        ("partly a wall", small.clone() + &line("Walls", [0.0, 0.0], [1.0, 0.0]), many("Doors", "B")),
        ("a plan's size", rect("0", [0.0, 0.0], [12.0, 9.0]), many("Units", "B")),
        ("one small building", rect("0", [0.0, 0.0], [6.0, 5.0]), insert("0", "B", [0.0, 0.0], "")),
        ("squashed flat", small.clone(), insert("X", "B", [0.0, 0.0], "43\n0\n")),
        ("a hatch", small.clone() + hatch, many("Columns", "B")),
        ("flat 3D faces", flat.to_string(), many("Slabs", "B")),
    ] {
        let (e, r) = import(&dxf(&[("B", [0.0, 0.0], &block)], &ents));
        assert_eq!((r["components"].as_u64(), e.model.instances.len()), (Some(0), 0), "{why}: {r}");
        assert!(!e.model.edges.is_empty(), "{why}");
    }
    // a small block placed once is a part all the same
    let (_, r) = import(&dxf(&[("B", [0.0, 0.0], &small)], &insert("Furniture", "B", [0.0, 0.0], "")));
    assert_eq!(r["components"], 1, "{r}");
}

#[test]
fn parts_inside_a_plan_that_is_one_block_are_components() {
    let desk = rect("0", [0.0, 0.0], [1.4, 0.7]);
    let set = insert("0", "Desk", [0.0, 0.0], "") + &insert("0", "Desk", [1.4, 0.7], "50\n180\n");
    let plan = rect("Walls", [0.0, 0.0], [9.0, 6.0]) + &insert("Furniture", "Set", [2.0, 2.0], "") + &insert("Furniture", "Set", [6.0, 2.0], "");
    let (e, r) = import(&dxf(&[("Desk", [0.0, 0.0], &desk), ("Set", [0.0, 0.0], &set), ("Plan", [0.0, 0.0], &plan)], &insert("0", "Plan", [100.0, 0.0], "")));
    assert_eq!((r["components"].as_u64(), r["placements"].as_u64()), (Some(1), Some(2)), "{r}");
    assert!(e.model.definitions.values().all(|d| d.name == "Set"));
    let x: Vec<f64> = e.model.instances.values().map(|i| i.transform.w_axis.x).collect();
    assert_eq!(x, [102.0, 106.0]);
    assert_eq!(e.model.faces.len(), 1, "the room is whole: a component cuts no hole in it");
}

#[test]
fn a_solid_block_keeps_its_faces_and_a_hidden_layer_hides_it() {
    let tent = "0\n3DFACE\n8\n0\n10\n0\n20\n0\n30\n0\n11\n1\n21\n0\n31\n0\n12\n1\n22\n1\n32\n1\n13\n0\n23\n1\n33\n1\n";
    let text = dxf(&[("*U12", [0.0, 0.0], tent)], &(insert("Tents", "*U12", [0.0, 0.0], "") + &insert("Tents", "*U12", [3.0, 0.0], "") + &line("Ground", [0.0, 0.0], [9.0, 0.0])));
    let (e, r) = import(&text);
    assert_eq!((r["components"].as_u64(), r["faces"].as_u64(), e.model.world_faces().len()), (Some(1), Some(2), 2), "{r}");
    assert_eq!(e.model.definitions.values().next().unwrap().name, "U12");
    let off = text.replace("0\nSECTION\n2\nBLOCKS\n", "0\nSECTION\n2\nTABLES\n0\nLAYER\n2\nTents\n70\n1\n62\n7\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n");
    let (mut e, r) = import(&off);
    assert_eq!((r["hidden_layers"].as_u64(), e.model.world_faces().len(), e.model.world_edges().len()), (Some(1), 0, 1), "{r}");
    run(&mut e, json!({"cmd": "tag_visible", "tag": "Tents", "visible": true}));
    assert_eq!(e.model.world_faces().len(), 2);
}

#[test]
fn a_window_block_still_opens_the_wall() {
    // two wall faces with a gap from x = 2 to 3.2, and a window block bridging it on its own layer
    let mut walls = String::new();
    for y in [0.0, 0.2] {
        walls += &line("Walls", [0.0, y], [2.0, y]);
        walls += &line("Walls", [3.2, y], [6.0, y]);
    }
    for x in [0.0, 6.0] {
        walls += &line("Walls", [x, 0.0], [x, 0.2]);
    }
    let w = line("0", [0.0, 0.0], [1.2, 0.0]) + &line("0", [0.0, 0.2], [1.2, 0.2]);
    let (mut e, r) = import(&dxf(&[("Win", [0.0, 0.0], &w)], &(walls + &insert("Windows", "Win", [2.0, 0.0], ""))));
    assert_eq!(r["components"], 1, "{r}");
    let r = run(&mut e, json!({"cmd": "raise_walls", "group": r["group"], "height": 2.5}));
    assert_eq!((r["walls"].as_u64(), r["windows"].as_u64()), (Some(2), Some(1)), "{r}");
}

/// A door drawn on three layers: the frame on the layer it is placed on, a leaf and a swing on their own.
fn door(off: &str) -> String {
    let b = line("0", [0.0, 0.0], [0.0, 0.1]) + &line("Leaf", [0.0, 0.0], [0.0, 0.9]) + &line("Swing", [0.0, 0.9], [0.9, 0.0]);
    let ents: String = (0..4).map(|i| insert("Doors", "Door", [i as f64 * 2.0, 0.0], "")).collect();
    dxf(&[("Door", [0.0, 0.0], &b)], &ents).replacen("0\nSECTION\n2\nBLOCKS\n", &format!("0\nSECTION\n2\nTABLES\n{off}0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n"), 1)
}

#[test]
fn a_block_on_several_layers_is_a_component_whose_layers_still_turn_off() {
    let (mut e, r) = import(&door("0\nLAYER\n2\nSwing\n70\n0\n62\n-1\n"));
    assert_eq!((r["components"].as_u64(), r["placements"].as_u64(), r["layers"].as_u64(), r["hidden_layers"].as_u64()), (Some(1), Some(4), Some(3), Some(1)), "{r}");
    assert_eq!(e.model.tag_colors["Swing"], [1.0, 0.0, 0.0], "a layer only a component draws on has its look too");
    assert_eq!(drawn(&e).len(), 8, "the swing is off in the drawing");
    let set = |e: &mut Engine, tag: &str, on: bool| { run(e, json!({"cmd": "tag_visible", "tag": tag, "visible": on})); };
    set(&mut e, "Swing", true);
    assert_eq!(drawn(&e).len(), 12);
    set(&mut e, "Leaf", false);
    assert_eq!(drawn(&e).len(), 8);
    set(&mut e, "Doors", false);
    assert_eq!(drawn(&e).len(), 0, "the layer they are placed on hides all of it");
}

#[test]
fn an_off_layer_hides_only_its_own_lines_and_a_frozen_one_the_whole_block() {
    let (off, r) = import(&door("0\nLAYER\n2\nDoors\n70\n0\n62\n-1\n"));
    assert_eq!((r["components"].as_u64(), drawn(&off).len()), (Some(0), 8), "the leaves and swings still show: {r}");
    let (frozen, r) = import(&door("0\nLAYER\n2\nDoors\n70\n1\n62\n1\n"));
    assert_eq!((r["components"].as_u64(), drawn(&frozen).len()), (Some(1), 0), "{r}");
}
