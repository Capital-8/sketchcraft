//! Labels that lie in the model at their own size and angle, and CAD text that comes in as them (#851).
use glam::DVec3;
use serde_json::{json, Value};
use sketchcraft::model::{Annotation, FlatText};
use sketchcraft::Engine;

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{r}");
    r
}

fn dxf(blocks: &str, ents: &str) -> String {
    format!("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n{blocks}0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{ents}0\nENDSEC\n0\nEOF\n")
}

/// The one label of a drawing: its point, words and how it lies.
fn label(blocks: &str, ents: &str) -> (DVec3, String, FlatText) {
    let mut e = Engine::new();
    let r = run(&mut e, json!({"cmd": "import_dxf", "text": dxf(blocks, ents)}));
    assert_eq!(r["labels"], 1, "{r}");
    match &e.model.annotations[0] {
        Annotation::Text { at, text, flat: Some(f), .. } => (*at, text.clone(), (**f).clone()),
        a => panic!("{a:?}"),
    }
}

fn near(a: DVec3, b: [f64; 3]) {
    assert!((a - DVec3::from(b)).length() < 1e-9, "{a} is not {b:?}");
}

#[test]
fn text_keeps_its_height_angle_and_alignment() {
    // plain: at its first point, along x
    let (at, text, f) = label("", "0\nTEXT\n8\nN\n10\n1000\n20\n2000\n40\n250\n1\nKitchen\n");
    near(at, [1.0, 2.0, 0.0]);
    assert_eq!((text.as_str(), f.align), ("Kitchen", [0.0, 0.0]));
    assert!((f.height - 0.25).abs() < 1e-12);
    near(f.along, [1.0, 0.0, 0.0]);
    near(f.up, [0.0, 1.0, 0.0]);
    // turned a quarter, right and top aligned: at its second point
    let (at, _, f) = label("", "0\nTEXT\n8\nN\n10\n1\n20\n2\n11\n3000\n21\n0\n40\n100\n50\n90\n72\n2\n73\n3\n1\nA\n");
    near(at, [3.0, 0.0, 0.0]);
    near(f.along, [0.0, 1.0, 0.0]);
    near(f.up, [-1.0, 0.0, 0.0]);
    assert_eq!(f.align, [1.0, 1.0]);
    // fitted between two points: starts at the first and points at the second
    let (at, _, f) = label("", "0\nTEXT\n8\nN\n10\n1000\n20\n0\n11\n1000\n21\n500\n40\n100\n72\n5\n1\nA\n");
    near(at, [1.0, 0.0, 0.0]);
    near(f.along, [0.0, 1.0, 0.0]);
    // no height: a label as before
    let mut e = Engine::new();
    run(&mut e, json!({"cmd": "import_dxf", "text": dxf("", "0\nTEXT\n8\nN\n10\n0\n20\n0\n1\nA\n")}));
    assert!(matches!(&e.model.annotations[0], Annotation::Text { flat: None, .. }));
}

#[test]
fn paragraphs_keep_their_lines_and_wrap_to_their_box() {
    let (_, text, f) = label("", "0\nMTEXT\n8\nN\n10\n0\n20\n0\n40\n100\n71\n5\n11\n0\n21\n1\n31\n0\n1\n{\\fArial|b1;Living  room}\\P24 m\\U+00B2\n");
    assert_eq!(text, "Living room\n24 m\u{b2}");
    assert_eq!(f.align, [0.5, 0.5]);
    near(f.along, [0.0, 1.0, 0.0]);
    near(f.up, [-1.0, 0.0, 0.0]);
    // 1 to 9 are the corners, sides and middle, from the top left
    for (k, want) in [(1, [0.0, 1.0]), (3, [1.0, 1.0]), (4, [0.0, 0.5]), (8, [0.5, 0.0])] {
        assert_eq!(label("", &format!("0\nMTEXT\n8\nN\n10\n0\n20\n0\n40\n100\n71\n{k}\n1\nA\n")).2.align, want, "{k}");
    }
    let words = "all walls are to be checked on site before any work starts";
    let (_, text, _) = label("", &format!("0\nMTEXT\n8\nN\n10\n0\n20\n0\n40\n100\n41\n1500\n71\n1\n1\n{words}\n"));
    assert!(text.lines().count() >= 3 && text.lines().all(|l| l.len() < 24), "{text:?}");
    assert_eq!(text.replace('\n', " "), words, "every word is there");
}

#[test]
fn text_in_a_block_turns_and_grows_with_it_and_never_reads_backwards() {
    let b = "0\nBLOCK\n8\n0\n2\nB\n10\n0\n20\n0\n30\n0\n0\nTEXT\n8\n0\n10\n100\n20\n0\n40\n50\n1\nWC\n0\nENDBLK\n";
    let (at, _, f) = label(b, "0\nINSERT\n8\nN\n2\nB\n10\n1000\n20\n0\n41\n2\n42\n2\n43\n2\n50\n90\n");
    near(at, [1.0, 0.2, 0.0]);
    assert!((f.height - 0.1).abs() < 1e-12);
    near(f.along, [0.0, 1.0, 0.0]);
    // mirrored left to right: it still reads left to right, ending where it began
    let (at, _, f) = label(b, "0\nINSERT\n8\nN\n2\nB\n10\n1000\n20\n0\n41\n-1\n");
    near(at, [0.9, 0.0, 0.0]);
    near(f.along, [1.0, 0.0, 0.0]);
    near(f.up, [0.0, 1.0, 0.0]);
    assert_eq!(f.align, [1.0, 0.0]);
}

#[test]
fn lines_start_where_the_alignment_puts_them() {
    let f = FlatText::new(0.3, DVec3::X, DVec3::Y, [0.5, 1.0]).unwrap();
    // two lines from the top: the first line's feet are one letter below the point
    near(f.line_start(DVec3::ZERO, 0, 2, 4.0), [-2.0, -0.3, 0.0]);
    near(f.line_start(DVec3::ZERO, 1, 2, 1.0), [-0.5, -0.8, 0.0]);
    for bad in [(0.0, DVec3::X, DVec3::Y), (f64::NAN, DVec3::X, DVec3::Y), (1.0, DVec3::ZERO, DVec3::Y), (1.0, DVec3::X, DVec3::X)] {
        assert!(FlatText::new(bad.0, bad.1, bad.2, [0.0, 0.0]).is_none(), "{bad:?}");
    }
}

#[test]
fn a_flat_label_is_saved_and_an_ordinary_one_is_written_as_before() {
    let dir = sketchcraft::safety::TempDir::new("flat-text").unwrap();
    let f = dir.path().join("a.sketchcraft");
    let mut e = Engine::new();
    run(&mut e, json!({"cmd": "text", "at": [0, 0, 0], "text": "plain"}));
    run(&mut e, json!({"cmd": "save", "path": f}));
    let old: Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
    assert_eq!(old["format"], 1);
    assert!(old["annotations"][0].get("flat").is_none(), "{old}");
    run(&mut e, json!({"cmd": "text", "at": [1, 0, 0], "text": "flat", "height": 0.2, "angle": 90}));
    run(&mut e, json!({"cmd": "save", "path": f}));
    let new: Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
    assert_eq!(new["needs"], json!(["flat_text"]));
    let mut back = Engine::new();
    run(&mut back, json!({"cmd": "open", "path": f}));
    assert!(back.read_only.is_none());
    assert_eq!(serde_json::to_value(&back.model.annotations).unwrap(), serde_json::to_value(&e.model.annotations).unwrap());
    for h in [json!(0), json!(-1), json!(1e9)] {
        let r = e.exec_json(&json!({"cmd": "text", "at": [0, 0, 0], "text": "x", "height": h}).to_string());
        assert_eq!(r["ok"], false, "{r}");
    }
}

/// The dark pixels of a picture from straight above: how many, and the box they fill.
fn ink(e: &mut Engine, dir: &std::path::Path) -> (usize, u32, u32) {
    let png = dir.join("a.png");
    run(e, json!({"cmd": "render", "out": png, "width": 400, "height": 400, "grid": false, "edges": false, "view": "top", "parallel": true, "ortho_height": 6}));
    let shot = image::open(&png).unwrap().to_rgb8();
    let dark: Vec<(u32, u32)> = shot.enumerate_pixels().filter(|(_, _, p)| p.0[0] < 110).map(|(x, y, _)| (x, y)).collect();
    let span = |v: Vec<u32>| v.iter().max().zip(v.iter().min()).map_or(0, |(a, b)| a - b + 1);
    (dark.len(), span(dark.iter().map(|d| d.0).collect()), span(dark.iter().map(|d| d.1).collect()))
}

#[test]
fn a_picture_shows_it_at_its_size_and_angle() {
    let dir = sketchcraft::safety::TempDir::new("flat-pic").unwrap();
    let shot = |height: f64, angle: f64| {
        let mut e = Engine::new();
        run(&mut e, json!({"cmd": "rect", "from": [-3, -3, 0], "to": [3, 3, 0]}));
        run(&mut e, json!({"cmd": "text", "at": [0, 0, 0], "text": "HHHH", "height": height, "angle": angle}));
        ink(&mut e, dir.path())
    };
    let (small, w, h) = shot(0.25, 0.0);
    let (big, w2, h2) = shot(0.5, 0.0);
    assert!(small > 50 && w > 2 * h, "{small} {w}x{h}");
    assert!((w2 as f64 / w as f64 - 2.0).abs() < 0.2 && (h2 as f64 / h as f64 - 2.0).abs() < 0.3, "{w}x{h} -> {w2}x{h2}");
    assert!(big > 3 * small);
    let (_, w, h) = shot(0.5, 90.0);
    assert!(h > 2 * w, "turned a quarter: {w}x{h}");
    // letters past plain English are drawn too
    let mut e = Engine::new();
    run(&mut e, json!({"cmd": "rect", "from": [-3, -3, 0], "to": [3, 3, 0]}));
    let bare = ink(&mut e, dir.path()).0;
    run(&mut e, json!({"cmd": "text", "at": [0, 0, 0], "text": "\u{b2}\u{416}\u{e9}", "height": 0.5}));
    assert!(ink(&mut e, dir.path()).0 > bare + 50);
}

#[test]
fn a_plan_on_a_sheet_prints_it_to_scale() {
    use sketchcraft::draft::{self, ir::Prim};
    use sketchcraft::layout::{PageSpec, ViewportSpec};
    let mut e = Engine::new();
    // (a plan needs a wall to cut)
    let f = run(&mut e, json!({"cmd": "rect", "from": [0, 0, 0], "to": [6, 0.2, 0]}))["face"].clone();
    run(&mut e, json!({"cmd": "pushpull", "face": f, "distance": 2.5, "toward": [0, 0, 1]}));
    run(&mut e, json!({"cmd": "text", "at": [1, 1, 0], "text": "Kitchen", "height": 0.25, "angle": 90}));
    let texts = |scale: &str| {
        let vp = ViewportSpec { view: "plan".into(), cut: Some(1.2), floor: Some(0.0), scale: Some(scale.into()), x: 20.0, y: 20.0, w: 260.0, h: 170.0, ..Default::default() };
        let page = PageSpec { title: "Plan".into(), viewports: vec![vp], table: vec![], ..Default::default() };
        let d = draft::sheet::build(&e.model, "A-1", "Test", vec![page], false, &[], "2026-11-17").unwrap();
        let mut found = vec![];
        d.pages[0].visit(&mut |p| if let Prim::Text(t) = p { if t.text == "Kitchen" { found.push(t.clone()) } });
        assert_eq!(found.len(), 1, "once: {found:?}");
        found.remove(0)
    };
    // capitals 250 mm high at 1:50 are 5 mm on paper
    let t = texts("1:50");
    assert!((t.size * 0.727 - 5.0).abs() < 0.01, "{t:?}");
    assert!((t.angle - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "{t:?}");
    assert!((texts("1:100").size * 2.0 - t.size).abs() < 0.01);
}
