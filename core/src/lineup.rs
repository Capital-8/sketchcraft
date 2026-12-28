//! Lining objects up and putting them on the ground (#1022, #1023): works out how far each picked group or component
//! goes. The commands in commands/draw.rs move them, or only answer with the steps (`dry_run`: the preview).

use crate::model::{Id, Model};
use anyhow::{bail, Result};
use glam::DVec3;
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum To {
    Low,
    Middle,
    High,
    /// the same gap between neighbours; the two at the ends stay
    Even,
}

/// Less than this is no move.
const SAME: f64 = 1e-9;

struct Thing {
    id: Id,
    low: DVec3,
    high: DVec3,
    locked: bool,
}

#[derive(Debug, Default)]
pub struct Plan {
    /// how far each goes, as seen in the model (not inside an open component)
    pub steps: Vec<(Id, DVec3)>,
    /// left where they are because they are locked
    pub locked: Vec<Id>,
}

impl Plan {
    fn add(&mut self, t: &Thing, by: DVec3) {
        if by.length() <= SAME {
        } else if t.locked {
            self.locked.push(t.id);
        } else {
            self.steps.push((t.id, by));
        }
    }
}

/// The picked groups and components with the box each fills. One inside another picked one goes along with it; one with
/// nothing to see is left out.
fn things(root: &Model, open_path: &[Id], ids: &[Id]) -> Result<Vec<Thing>> {
    let (active, ..) = Model::opened(root, open_path);
    let picked: BTreeSet<Id> = ids.iter().copied().collect();
    let mut out = Vec::new();
    for &id in &picked {
        crate::deadline::poll();
        let (parent, tag) = match (active.groups.get(&id), active.instances.get(&id)) {
            (Some(g), _) => (g.parent, None),
            (_, Some(i)) => (i.parent, Some(&i.tag)),
            _ => bail!("{id} is not a group or a component (make a group of loose faces first)"),
        };
        if active.ancestors(parent).iter().any(|g| picked.contains(g)) {
            continue;
        }
        let own = if tag.is_some() { parent } else { Some(id) };
        let locked = active.locked_by(own).is_some() || tag.is_some_and(|t| active.tag_locked(t));
        if let Ok((low, high)) = Model::shown_bounds(root, open_path, &[id]) {
            out.push(Thing { id, low, high, locked });
        }
    }
    if out.is_empty() {
        bail!("there is nothing there to measure");
    }
    Ok(out)
}

fn outer(all: &[Thing]) -> (DVec3, DVec3) {
    all.iter().fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(l, h), t| (l.min(t.low), h.max(t.high)))
}

/// Line up along `axis` with `stay`, or with the box around them all.
pub fn align(root: &Model, open_path: &[Id], ids: &[Id], axis: usize, to: To, stay: Option<Id>) -> Result<Plan> {
    if axis > 2 {
        bail!("axis is 0, 1 or 2");
    }
    let mut all = things(root, open_path, ids)?;
    let mut plan = Plan::default();
    let along = |d: f64| {
        let mut v = DVec3::ZERO;
        v[axis] = d;
        v
    };
    if to == To::Even {
        if all.len() < 3 {
            bail!("spacing evenly takes three objects or more");
        }
        all.sort_by(|a, b| (a.low[axis] + a.high[axis]).total_cmp(&(b.low[axis] + b.high[axis])));
        let last = all.len() - 1;
        let between = &all[1..last];
        let filled: f64 = between.iter().map(|t| t.high[axis] - t.low[axis]).sum();
        let gap = (all[last].low[axis] - all[0].high[axis] - filled) / last as f64;
        let mut at = all[0].high[axis] + gap;
        for t in between {
            let step = along(at - t.low[axis]);
            if t.locked && step.length() > SAME {
                bail!("one of the objects in between is locked: unlock it to space them evenly");
            }
            plan.add(t, step);
            at += t.high[axis] - t.low[axis] + gap;
        }
        return Ok(plan);
    }
    if all.len() < 2 {
        bail!("lining up takes two objects or more");
    }
    let place = |low: DVec3, high: DVec3| match to {
        To::Low => low[axis],
        To::High => high[axis],
        _ => (low[axis] + high[axis]) / 2.0,
    };
    let goal = match stay {
        Some(s) => match all.iter().find(|t| t.id == s) {
            Some(t) => place(t.low, t.high),
            None => bail!("the one that stays put ({s}) has to be one of the objects, and in sight"),
        },
        None => {
            let (low, high) = outer(&all);
            place(low, high)
        }
    };
    for t in all.iter().filter(|t| Some(t.id) != stay) {
        plan.add(t, along(goal - place(t.low, t.high)));
    }
    Ok(plan)
}

/// Down (or up) to the ground, each by itself or all `together` as they stand.
pub fn ground(root: &Model, open_path: &[Id], ids: &[Id], together: bool) -> Result<Plan> {
    let all = things(root, open_path, ids)?;
    let lowest = outer(&all).0.z;
    let mut plan = Plan::default();
    for t in &all {
        plan.add(t, DVec3::new(0.0, 0.0, -if together { lowest } else { t.low.z }));
    }
    if together && !plan.locked.is_empty() {
        bail!("one of the objects is locked: unlock it to move them together");
    }
    Ok(plan)
}
