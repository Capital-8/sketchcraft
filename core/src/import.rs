//! OBJ import. The file becomes one component (named after the file) placed
//! once; each `o`/`g` object is a group inside it. Built in bulk (see
//! `mesh`), so 200,000-triangle downloads load in seconds and later drawing
//! never has to look through them. Materials (color, see-through, finish, glow and
//! pictures) come from the `.mtl` file when it sits next to the OBJ, and pictures from
//! that folder or one inside it. Most OBJ files are Y-up (Blender's default export);
//! `up: "y"` turns them to SketchCraft's Z-up.

use crate::mesh::Mesh;
use crate::model::{Definition, Id, Instance, Material, Model};
use anyhow::{bail, Result};
use glam::{DMat4, DVec3};
use std::collections::HashMap;
use std::path::Path;

const DEFAULT: &str = "obj:Imported";

pub struct ImportResult {
    pub instance: Id,
    pub component: Id,
    pub groups: usize,
    pub faces: usize,
    pub skipped: usize,
    /// an OBJ's material files that were too big to read, so their colors are missing (20 at most)
    pub material_files_left_out: Vec<String>,
}

/// One material of an .mtl file, as far as SketchCraft has a place for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mtl {
    pub color: Option<[f32; 3]>,
    pub opacity: Option<f32>,
    pub roughness: Option<f32>,
    pub metalness: Option<f32>,
    pub emission: Option<f32>,
    /// pictures, by file name as the .mtl writes it
    pub picture: Option<MapRef>,
    pub roughness_map: Option<MapRef>,
    pub metalness_map: Option<MapRef>,
    pub normal_map: Option<MapRef>,
}

/// A picture an .mtl line names, with the options before the name that move it.
#[derive(Clone, Debug, PartialEq)]
pub struct MapRef {
    pub file: String,
    /// `-s`: how many times the picture repeats, and `-o`: how far it is moved
    pub scale: [f32; 2],
    pub offset: [f32; 2],
    /// `-bm`: how strong a normal map is
    pub strength: f32,
}

/// `[-option values]... file name` (the name may have spaces). None when no name is left.
fn map_ref(rest: &str) -> Option<MapRef> {
    let mut r = MapRef { file: String::new(), scale: [1.0; 2], offset: [0.0; 2], strength: 1.0 };
    let mut rest = rest.trim();
    while let Some(o) = rest.strip_prefix('-') {
        let (name, mut tail) = o.split_once(char::is_whitespace)?;
        // how many values each option takes: at most this many, and for the number ones only as many as are numbers
        let (most, numbers) = match name {
            "s" | "o" | "t" => (3, true),
            "mm" => (2, true),
            "bm" | "boost" | "texres" => (1, true),
            _ => (1, false),
        };
        let mut got = Vec::new();
        for k in 0..most {
            tail = tail.trim_start();
            // the last word is the file's name, never a value
            let Some((word, after)) = tail.split_once(char::is_whitespace) else { break };
            let n = word.parse::<f32>().ok().filter(|n| n.is_finite());
            if numbers && n.is_none() && k > 0 {
                break;
            }
            got.push(n);
            tail = after;
        }
        let v = |k: usize, or: f32| got.get(k).copied().flatten().unwrap_or(or);
        match name {
            "s" => r.scale = [v(0, 1.0), v(1, 1.0)],
            "o" => r.offset = [v(0, 0.0), v(1, 0.0)],
            "bm" => r.strength = v(0, 1.0).clamp(0.0, crate::model::MAX_NORMAL_STRENGTH),
            _ => {}
        }
        rest = tail.trim_start();
    }
    r.file = rest.to_string();
    (!r.file.is_empty()).then_some(r)
}

/// `newmtl` name -> material, from an .mtl file's text.
pub fn parse_mtl(text: &str) -> HashMap<String, Mtl> {
    let mut out: HashMap<String, Mtl> = HashMap::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        crate::deadline::poll();
        let line = line.trim();
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if word == "newmtl" {
            let name = rest.split_whitespace().collect::<Vec<_>>().join(" ");
            out.entry(name.clone()).or_default();
            cur = Some(name);
            continue;
        }
        let Some(m) = cur.as_ref().and_then(|n| out.get_mut(n)) else { continue };
        let nums: Vec<f32> = rest.split_whitespace().take(3).filter_map(|x| x.parse().ok()).filter(|x: &f32| x.is_finite()).collect();
        let unit = nums.first().map(|x| x.clamp(0.0, 1.0));
        match word {
            "Kd" if nums.len() == 3 => m.color = Some([0, 1, 2].map(|k| nums[k].clamp(0.0, 1.0))),
            // `Tr` is the other way round, and some programs write it wrong: `d` says it when both are there. One that is
            // wholly invisible is taken as solid: a part nobody can see or pick is no use
            "d" => m.opacity = unit.map(|d| if d == 0.0 { 1.0 } else { d }).or(m.opacity),
            "Tr" if m.opacity.is_none() => m.opacity = unit.map(|t| if t == 1.0 { 1.0 } else { 1.0 - t }),
            "Pr" => m.roughness = unit.or(m.roughness),
            // the older shininess, 0..1000, the way Blender turns roughness into it
            "Ns" if m.roughness.is_none() => m.roughness = nums.first().filter(|n| **n > 0.0).map(|n| 1.0 - (n.min(1000.0) / 1000.0).sqrt()),
            "Pm" => m.metalness = unit.or(m.metalness),
            "Ke" if nums.len() == 3 => m.emission = Some(nums[0].max(nums[1]).max(nums[2]).clamp(0.0, 100.0)).filter(|e| *e > 0.0),
            "map_Kd" => m.picture = map_ref(rest),
            "map_Pr" => m.roughness_map = map_ref(rest),
            "map_Pm" => m.metalness_map = map_ref(rest),
            // (`map_Bump` and `bump` are height pictures as often as normal maps, so only `norm` is one)
            "norm" => m.normal_map = map_ref(rest),
            _ => {}
        }
    }
    out
}

/// Most bytes of pictures one import reads, all of them together, and the most different ones.
const MAX_PICTURE_BYTES: u64 = 256 << 20;
const MAX_PICTURES: usize = 400;

/// The pictures an OBJ's materials name: read once each, from its own folder or one inside it.
struct Pictures<'a> {
    dir: Option<&'a Path>,
    read: HashMap<String, Option<String>>,
    left: u64,
}

impl Pictures<'_> {
    /// The picture as a data: URL. One that can't be used is noted, and its material keeps its color.
    fn get(&mut self, file: &str) -> Option<String> {
        if let Some(have) = self.read.get(file) {
            return have.clone();
        }
        let got = if self.read.len() >= MAX_PICTURES { Err("this file names more pictures than one import reads") } else { self.load(file) };
        if let Err(why) = &got {
            crate::safety::note_skipped(file, why);
        }
        // (past the limit nothing more is remembered: the names come from the file)
        if self.read.len() < MAX_PICTURES {
            self.read.insert(file.to_string(), got.clone().ok());
        }
        got.ok()
    }

    fn load(&mut self, file: &str) -> std::result::Result<String, &'static str> {
        use base64::Engine as _;
        const GONE: &str = "it isn't beside the OBJ file";
        let dir = self.dir.ok_or(GONE)?;
        // a name inside the OBJ's folder; a full path from the computer it was made on is looked for by its last part
        let slashes = file.replace('\\', "/");
        let full = slashes.starts_with('/') || slashes.contains(':');
        let name = if full { slashes.rsplit('/').next().unwrap_or_default() } else { slashes.trim_start_matches("./") };
        if name.is_empty() || name.contains(':') || name.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
            return Err(GONE);
        }
        // and still inside it once links are followed
        let at = std::fs::canonicalize(dir.join(name)).map_err(|_| GONE)?;
        if !std::fs::canonicalize(dir).is_ok_and(|d| at.starts_with(d)) {
            return Err(GONE);
        }
        let len = crate::safety::regular_len(&at).map_err(|_| GONE)?;
        if len > self.left {
            return Err("the pictures of this file are too big together");
        }
        let bytes = crate::safety::read_regular(&at, self.left).map_err(|_| "it can't be read")?;
        let kind = match bytes.as_slice() {
            [0x89, b'P', b'N', b'G', ..] => "png",
            [0xff, 0xd8, 0xff, ..] => "jpeg",
            _ => return Err("only PNG and JPEG pictures come in"),
        };
        let data = format!("data:image/{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes));
        crate::safety::check_picture(&data).map_err(|_| "it is damaged or too large")?;
        self.left -= len;
        Ok(data)
    }
}

/// The material SketchCraft makes of one from an .mtl file. `mapped`: the file says where pictures go on its faces.
fn material_of(mtl: &Mtl, mapped: bool, pictures: &mut Pictures) -> Material {
    let mut m = Material { color: mtl.color.unwrap_or(if mtl.picture.is_some() { [1.0; 3] } else { [0.8; 3] }), texture: None, opacity: mtl.opacity.unwrap_or(1.0), roughness: mtl.roughness, metalness: mtl.metalness, emission: mtl.emission, ..Default::default() };
    if !mapped {
        return m;
    }
    let mut get = |r: &Option<MapRef>| r.as_ref().and_then(|r| pictures.get(&r.file));
    m.texture = get(&mtl.picture).map(|data| crate::model::Texture { data, width: 1.0, height: 1.0, project: None, origin: None });
    let maps = crate::model::PbrMaps { roughness: get(&mtl.roughness_map), metalness: get(&mtl.metalness_map), normal: get(&mtl.normal_map), normal_strength: mtl.normal_map.as_ref().map_or(1.0, |r| r.strength) };
    if maps.roughness.is_some() || maps.metalness.is_some() || maps.normal.is_some() {
        m.maps = Some(maps);
    }
    m
}

pub fn import_obj(m: &mut Model, text: &str, dir: Option<&Path>, name: &str, y_up: bool, scale: f64, at: DVec3) -> Result<ImportResult> {
    let mut verts: Vec<DVec3> = Vec::new();
    // places in the pictures (`vt`)
    let mut places: Vec<[f32; 2]> = Vec::new();
    let mut mtls: HashMap<String, Mtl> = HashMap::new();
    // objects in file order: (name, faces as (points, their places in the picture (none, or one each), material))
    type ObjFace = (Vec<u32>, Vec<u32>, Option<String>);
    let mut objects: Vec<(String, Vec<ObjFace>)> = Vec::new();
    let mut material: Option<String> = None;
    let mut skipped = 0;
    // The numbers of the vertex and face lines are read in chunks on every core (a big OBJ is mostly these); what they
    // mean (negative face numbers count back from the vertices so far, objects, materials) is worked out below, in file order (#31).
    enum Num {
        V(Option<[f64; 3]>),
        /// each corner's point and place in the picture (0: none)
        F(Vec<(i64, i64)>),
        Vt([f32; 2]),
        Other,
    }
    // read in blocks of lines, so the numbers waiting for the in-order pass are a block's worth, not the whole file's
    const BLOCK: usize = 100_000;
    let mut all_lines = text.lines();
    // each material file is read once, however many lines name it
    let mut libs: std::collections::HashSet<String> = Default::default();
    let mut libs_left = crate::safety::MAX_MTL_BYTES;
    let mut left_out: Vec<String> = vec![];
    loop {
    let lines: Vec<&str> = all_lines.by_ref().take(BLOCK).collect();
    if lines.is_empty() {
        break;
    }
    let nums: Vec<Num> = crate::par::map(&lines, 4096, |line| {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let c: Vec<f64> = it.take(3).filter_map(|x| x.parse().ok()).collect();
                Num::V((c.len() >= 3).then(|| [c[0], c[1], c[2]]))
            }
            // a face of more corners than the program works with is refused below; the line is not read past that
            Some("f") => Num::F(it.filter_map(|t| {
                let mut p = t.split('/');
                Some((p.next()?.parse::<i64>().ok()?, p.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0)))
            }).take(crate::model::MAX_FACE_CORNERS + 1).collect()),
            Some("vt") => {
                let mut c = it.map(|x| x.parse::<f32>().ok().filter(|x| x.is_finite()).unwrap_or(0.0));
                Num::Vt([c.next().unwrap_or(0.0), c.next().unwrap_or(0.0)])
            }
            _ => Num::Other,
        }
    });
    for (line, num) in lines.iter().zip(nums) {
        crate::deadline::poll();
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let Num::V(Some(c)) = num else { bail!("bad vertex line: {line}") };
                let p = if y_up { DVec3::new(c[0], -c[2], c[1]) } else { DVec3::new(c[0], c[1], c[2]) };
                verts.push(p * scale);
            }
            Some("o") | Some("g") => {
                let n = it.collect::<Vec<_>>().join(" ");
                // `g` right after `o` (or repeated names) adds nothing
                if objects.last().map_or(false, |(_, f)| f.is_empty()) {
                    objects.pop();
                }
                objects.push((if n.is_empty() { "Part".into() } else { n }, Vec::new()));
            }
            Some("mtllib") => {
                let file = it.collect::<Vec<_>>().join(" ");
                // the material file sits beside the OBJ: a bare file name, never a path out of its folder
                let plain = !file.is_empty() && std::path::Path::new(&file).file_name().is_some_and(|n| n == std::ffi::OsStr::new(&file)) && !file.contains(['/', '\\', ':']);
                if let Some(at) = dir.filter(|_| plain && libs.insert(file.clone())).map(|d| d.join(&file)) {
                    match crate::safety::read_regular_string(&at, libs_left) {
                        Ok(t) => {
                            libs_left = libs_left.saturating_sub(t.len() as u64);
                            mtls.extend(parse_mtl(&t));
                        }
                        // (one that isn't there is nothing to tell: many OBJ files name a material file they came without)
                        Err(_) if std::fs::metadata(&at).is_ok_and(|f| f.is_file() && f.len() > libs_left) => {
                            if left_out.len() < 20 {
                                left_out.push(file.chars().take(80).collect());
                            }
                        }
                        Err(_) => {}
                    }
                }
            }
            Some("vt") => {
                if let Num::Vt(at) = num {
                    places.push(at);
                }
            }
            Some("usemtl") => material = Some(it.collect::<Vec<_>>().join(" ")),
            Some("f") => {
                let n = verts.len() as i64;
                let Num::F(raw) = num else { continue };
                if raw.len() > crate::model::MAX_FACE_CORNERS {
                    bail!("a face in this OBJ file has more than {} corners, and SketchCraft works with faces of up to that many: split it into smaller faces in the program that made it, so it was not imported", crate::model::MAX_FACE_CORNERS);
                }
                let place = |j: i64| match j {
                    0 => None,
                    j if j < 0 => usize::try_from(places.len() as i64 + j).ok(),
                    j => usize::try_from(j - 1).ok(),
                }.filter(|&j| j < places.len()).map(|j| j as u32);
                let corners: Vec<(u32, Option<u32>)> = raw
                    .into_iter()
                    .map(|(i, j)| (if i < 0 { n + i } else { i - 1 }, j))
                    .filter(|&(i, _)| i >= 0 && i < n)
                    .map(|(i, j)| (i as u32, place(j)))
                    .collect();
                let idx: Vec<u32> = corners.iter().map(|c| c.0).collect();
                // every corner has a place in the picture, or the face has none
                let on: Vec<u32> = corners.iter().map(|c| c.1).collect::<Option<_>>().unwrap_or_default();
                if idx.len() < 3 {
                    skipped += 1;
                    continue;
                }
                if objects.is_empty() {
                    objects.push(("Part".into(), Vec::new()));
                }
                objects.last_mut().unwrap().1.push((idx, on, material.clone()));
            }
            _ => {}
        }
    }
    }
    objects.retain(|(_, f)| !f.is_empty());
    if objects.is_empty() {
        bail!("no faces in this OBJ file");
    }

    // the materials the faces use, under names of their own when the model has different ones by the same name
    let used: std::collections::BTreeSet<&String> = objects.iter().flat_map(|(_, f)| f.iter().filter_map(|f| f.2.as_ref())).filter(|k| mtls.contains_key(*k)).collect();
    let mut pictures = Pictures { dir, read: HashMap::new(), left: MAX_PICTURE_BYTES };
    let mut materials: HashMap<&String, (String, Material)> = HashMap::new();
    for name in used {
        crate::deadline::poll();
        let mat = material_of(&mtls[name], !places.is_empty(), &mut pictures);
        let base = format!("obj:{name}");
        let key = std::iter::once(base.clone()).chain((2..).map(|k| format!("{base} {k}"))).find(|k| m.materials.get(k).is_none_or(|have| *have == mat)).unwrap_or(base);
        materials.insert(name, (key, mat));
    }

    let mut def = Model::default();
    let mut faces = 0;
    for (oname, list) in &objects {
        crate::deadline::poll();
        let g = def.begin_group(oname.clone());
        let mut mesh = Mesh::new(&mut def, Some(g));
        for (idx, on, mat) in list {
            let pts: Vec<DVec3> = idx.iter().map(|&i| verts[i as usize]).collect();
            let mat = mat.as_ref().and_then(|k| Some((materials.get(k)?, &mtls[k])));
            // unpainted faces get a neutral paint: imported meshes often have
            // their backs facing out, which would show as blue
            let key = Some(mat.map_or_else(|| DEFAULT.to_string(), |(m, _)| m.0.clone()));
            // where a picture goes is kept only for a face that shows one
            let shows = mat.filter(|((_, m), _)| !on.is_empty() && (m.texture.is_some() || m.maps.is_some()));
            if let Some((_, mtl)) = shows {
                let by = mtl.picture.as_ref().or(mtl.normal_map.as_ref()).or(mtl.roughness_map.as_ref()).or(mtl.metalness_map.as_ref());
                let (s, o) = by.map_or(([1.0; 2], [0.0; 2]), |r| (r.scale, r.offset));
                let at = |k: usize| {
                    let p = places[on[k] as usize];
                    [p[0] * s[0] + o[0], p[1] * s[1] + o[1]]
                };
                // a corner is asked for by its point, which may have been joined with one a hair away
                let by_point: HashMap<[u64; 3], usize> = pts.iter().enumerate().rev().map(|(k, p)| (p.to_array().map(f64::to_bits), k)).collect();
                let uv = |p: DVec3| {
                    let k = by_point.get(&p.to_array().map(f64::to_bits)).copied();
                    at(k.unwrap_or_else(|| (0..pts.len()).min_by(|&a, &b| pts[a].distance_squared(p).total_cmp(&pts[b].distance_squared(p))).unwrap_or(0)))
                };
                mesh.face_mapped(&pts, &[], key, Some(&uv));
            } else {
                mesh.face(&pts, &[], key);
            }
            mesh.check_size()?;
        }
        let (f, s) = mesh.finish();
        faces += f;
        skipped += s;
        def.active_group = None;
    }
    let plain = Material { color: [0.9, 0.9, 0.88], texture: None, opacity: 1.0, ..Default::default() };
    for (key, mat) in materials.into_values().chain([(DEFAULT.to_string(), plain)]) {
        def.materials.insert(key.clone(), mat.clone());
        m.materials.entry(key).or_insert(mat);
    }
    let component = m.new_id();
    m.definitions.insert(component, Definition { name: name.to_string(), model: std::sync::Arc::new(def), attrs: Default::default(), source: None, cuts: false, face_me: false, cut: None });
    let instance = m.new_id();
    m.instances.insert(instance, Instance { parent: None, def: component, name: name.to_string(), transform: DMat4::from_translation(at), tag: None, hidden: false, attrs: Default::default() });
    Ok(ImportResult { instance, component, groups: objects.len(), faces, skipped, material_files_left_out: left_out })
}
