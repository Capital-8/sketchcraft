//! Rooms drawn line by line that aren't square to the axes: every wall fills in (#1050). The view draws from
//! coordinates rounded to 0.01 mm (scene.rs), so what it snaps to, and the points it sends, are a hair off.
use serde_json::{json, Value};
use sketchcraft::Engine;

type P = [f64; 3];

fn run(e: &mut Engine, v: Value) -> Value {
    let r = e.exec_json(&v.to_string());
    assert_eq!(r["ok"], true, "{v} -> {r}");
    r
}

/// A point as the view sees it.
fn seen(p: P) -> P {
    p.map(|c| (((c as f32) as f64 * 1e5).round() / 1e5) as f32 as f64)
}

fn line(e: &mut Engine, a: P, b: P) -> usize {
    run(e, json!({"cmd": "line", "points": [a, b]}))["faces"].as_array().map_or(0, |f| f.len())
}

fn count(e: &mut Engine, what: &str) -> usize {
    run(e, json!({"cmd": "info"}))[what].as_u64().unwrap() as usize
}

/// The floor of room `i`: turned, and off any round number.
fn floor(i: usize) -> [P; 4] {
    let (t, l, w) = (0.0137 * i as f64 + 0.1, 3.0 + 0.0371234 * i as f64, 2.0 + 0.0212345 * i as f64);
    let (u, v) = ([t.cos(), t.sin()], [-t.sin(), t.cos()]);
    let o = [1.2345678 + 0.0412345 * i as f64, -2.3456789];
    let at = |a: f64, b: f64| [o[0] + u[0] * a + v[0] * b, o[1] + u[1] * a + v[1] * b, 0.0];
    [at(0.0, 0.0), at(l, 0.0), at(l, w), at(0.0, w)]
}

fn draw_floor(e: &mut Engine, f: &[P; 4]) {
    for k in 0..4 {
        line(e, f[k], if k == 3 { seen(f[0]) } else { f[k + 1] });
    }
}

const ROOMS: usize = 200;

/// Up from a corner, along Parallel to Edge as far as looks right, and back down to the next corner.
fn one_wall(i: usize) -> bool {
    let (f, mut e) = (floor(i), Engine::new());
    draw_floor(&mut e, &f);
    let (c, d) = (seen(f[0]), seen(f[1]));
    let up = [c[0], c[1], 2.4 + 0.0012345 * i as f64];
    let s = 1.0 + 0.0011 * (i % 90) as f64;
    let t = [up[0] + (d[0] - c[0]) * s, up[1] + (d[1] - c[1]) * s, up[2]];
    line(&mut e, c, up);
    line(&mut e, up, t);
    line(&mut e, t, d) == 1
}

/// All four walls round the room, each top corner lined up over the one below; the lid closes with the last line.
fn whole_room(i: usize) -> bool {
    let (f, mut e) = (floor(i), Engine::new());
    draw_floor(&mut e, &f);
    let h = 2.4 + 0.0012345 * i as f64;
    let c = seen(f[0]);
    let first = [c[0], c[1], h];
    line(&mut e, c, first);
    let mut at = first;
    for k in 1..4 {
        let d = seen(f[k]);
        let t = [d[0], d[1], at[2]];
        line(&mut e, at, t);
        line(&mut e, t, d);
        at = seen(t);
    }
    line(&mut e, at, seen(first));
    count(&mut e, "faces") == 6
}

/// A line from a point on one side of the floor to a point on the opposite side.
fn across_the_floor(i: usize) -> bool {
    let (f, mut e) = (floor(i), Engine::new());
    draw_floor(&mut e, &f);
    let on = |a: P, b: P, t: f64| { let (a, b) = (seen(a), seen(b)); [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t) };
    line(&mut e, on(f[0], f[1], 0.31), on(f[2], f[3], 0.64));
    count(&mut e, "faces") == 2
}

fn missed(draw: fn(usize) -> bool) -> Vec<usize> {
    (0..ROOMS).filter(|&i| !draw(i)).collect()
}

#[test]
fn a_wall_drawn_along_a_parallel_fills_in() {
    let m = missed(one_wall);
    assert!(m.is_empty(), "{} of {ROOMS} walls stayed empty: {m:?}", m.len());
}

#[test]
fn every_wall_of_a_turned_room_and_its_lid_fill_in() {
    let m = missed(whole_room);
    assert!(m.is_empty(), "{} of {ROOMS} rooms had a side missing: {m:?}", m.len());
}

#[test]
fn a_line_between_two_turned_edges_cuts_the_face() {
    let m = missed(across_the_floor);
    assert!(m.is_empty(), "{} of {ROOMS} floors were not cut: {m:?}", m.len());
}

#[test]
fn a_loop_that_is_not_flat_stays_open_and_nothing_moves() {
    let mut e = Engine::new();
    let p: [P; 4] = [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 2.0, 0.0005], [0.0, 2.0, 0.0]];
    for k in 0..4 {
        assert_eq!(line(&mut e, p[k], p[(k + 1) % 4]), 0, "half a millimeter off is not flat");
    }
    let r = run(&mut e, json!({"cmd": "line", "points": [p[2], [3.0, 2.0, 1.0]]}));
    assert_eq!(r["faces"].as_array().map_or(0, |f| f.len()), 0);
    assert_eq!(count(&mut e, "vertices"), 5);
}
