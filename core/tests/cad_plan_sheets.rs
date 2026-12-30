//! A CAD floor plan prints on a plan sheet: its lines lie on the floor, where a plan otherwise draws nothing (#851).
use serde_json::{json, Value};
use sketchcraft::draft::{self, ir::Prim};
use sketchcraft::layout::{PageSpec, ViewportSpec};
use sketchcraft::Engine;

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{r}");
    r
}

fn line(layer: &str, a: [f64; 2], b: [f64; 2]) -> String {
    format!("0\nLINE\n8\n{layer}\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n", a[0], a[1], b[0], b[1])
}

/// In meters: two lines, and a door block placed twice.
fn drawing() -> String {
    let door = line("0", [0.0, 0.0], [0.9, 0.0]) + &line("0", [0.9, 0.0], [0.9, 0.05]);
    let at = |x: f64| format!("0\nINSERT\n8\nDoors\n2\nDoor\n10\n{x}\n20\n2\n");
    format!(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n8\n0\n2\nDoor\n10\n0\n20\n0\n30\n0\n{door}0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{}{}{}{}0\nENDSEC\n0\nEOF\n",
        line("Lines", [0.0, 0.0], [6.0, 0.0]), line("Lines", [6.0, 0.0], [6.0, 4.0]), at(1.0), at(3.0)
    )
}

fn with_drawing() -> (Engine, u64) {
    let mut e = Engine::new();
    let g = run(&mut e, json!({"cmd": "import_dxf", "text": drawing()}))["group"].as_u64().unwrap();
    (e, g)
}

fn plan(e: &Engine, floor: Option<f64>, scale: Option<&str>) -> Result<Vec<([f64; 2], [f64; 2])>, String> {
    let vp = ViewportSpec { view: "plan".into(), cut: Some(floor.unwrap_or(0.0) + 1.2), floor, scale: scale.map(Into::into), x: 20.0, y: 20.0, w: 260.0, h: 170.0, ..Default::default() };
    let page = PageSpec { title: "Plan".into(), viewports: vec![vp], table: vec![], ..Default::default() };
    let d = draft::sheet::build(&e.model, "A-1", "Test", vec![page], false, &[], "2026-12-30").map_err(|e| e.to_string())?;
    let mut out = vec![];
    // the viewport's own lines: those inside its frame
    for p in &d.pages[0].items {
        if let Prim::Group(g) = p {
            for p in draft::ir::expanded(&g.children).iter() {
                if let Prim::Path(p) = p {
                    let ends: Vec<[f64; 2]> = p.segs.iter().filter_map(|s| match s { draft::ir::Seg::M(a) | draft::ir::Seg::L(a) => Some(*a), _ => None }).collect();
                    out.extend(ends.windows(2).map(|w| (w[0], w[1])));
                }
            }
        }
    }
    Ok(out)
}

fn lengths(e: &Engine, floor: Option<f64>) -> Vec<i64> {
    let mut v: Vec<i64> = plan(e, floor, Some("1:50")).unwrap().iter().map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]).round() as i64).collect();
    v.sort();
    v
}

/// 6 m, 4 m and two doors at 1:50, in millimetres.
const PRINTED: [i64; 6] = [1, 1, 18, 18, 80, 120];

#[test]
fn a_drawing_with_nothing_built_on_it_prints_to_scale() {
    let (e, _) = with_drawing();
    assert_eq!(lengths(&e, Some(0.0)), PRINTED);
    // and with the floor worked out from the cut
    assert_eq!(lengths(&e, None), PRINTED);
    // fitted: it fills the frame, not a speck in it
    let fit = plan(&e, Some(0.0), None).unwrap();
    let widest = fit.iter().map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f64::max);
    assert!((200.0..=260.0).contains(&widest), "{widest}");
    // it is on this floor only
    assert!(plan(&e, Some(3.0), Some("1:50")).unwrap_err().contains("nothing is cut"));
}

#[test]
fn hidden_layers_stay_off_the_sheet_and_ungrouping_keeps_the_rest() {
    let (mut e, g) = with_drawing();
    run(&mut e, json!({"cmd": "tag_visible", "tag": "Doors", "visible": false}));
    assert_eq!(lengths(&e, Some(0.0)), [80, 120]);
    run(&mut e, json!({"cmd": "ungroup", "id": g}));
    assert_eq!(lengths(&e, Some(0.0)), [80, 120]);
}

#[test]
fn it_is_saved_and_copied_and_models_without_a_drawing_are_written_as_before() {
    let dir = sketchcraft::safety::TempDir::new("cad-plan").unwrap();
    let f = dir.path().join("a.sketchcraft");
    let (mut e, _) = with_drawing();
    run(&mut e, json!({"cmd": "save", "path": f}));
    let mut back = Engine::new();
    run(&mut back, json!({"cmd": "open", "path": f}));
    assert_eq!(lengths(&back, Some(0.0)), PRINTED);
    let mut e = Engine::new();
    run(&mut e, json!({"cmd": "begin_group", "name": "A"}));
    run(&mut e, json!({"cmd": "rect", "from": [0, 0, 0], "to": [1, 1, 0]}));
    run(&mut e, json!({"cmd": "end_group"}));
    run(&mut e, json!({"cmd": "save", "path": f}));
    assert!(!std::fs::read_to_string(&f).unwrap().contains("\"drawing\""));
}

#[test]
fn what_you_draw_on_the_floor_still_does_not_print() {
    let (mut e, _) = with_drawing();
    run(&mut e, json!({"cmd": "rect", "from": [10, 0, 0], "to": [13, 1, 0]}));
    assert_eq!(lengths(&e, Some(0.0)), PRINTED);
}
