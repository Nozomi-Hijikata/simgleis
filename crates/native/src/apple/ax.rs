use super::bridge::Bridge;
use super::*;
use crate::{Query, Sample};
use objc2_foundation::{NSPoint, NSRect};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

fn field(el: &AnyObject, name: &str) -> Option<String> {
    let v = value(el, name)?;
    let s = if unsafe { msg_send![&*v,isKindOfClass:class!(NSAttributedString)] } {
        string(&*value(&v, "string")?)
    } else {
        string(&v)
    };
    (!s.is_empty()).then_some(s)
}

impl Bridge {
    fn element(&self, translation: &AnyObject) -> Option<Obj> {
        unsafe {
            let _: () = msg_send![translation,setBridgeDelegateToken:&*self.token];
            msg_send![&*self.translator,macPlatformElementFromTranslation:translation]
        }
    }
    fn frame(&self, el: &AnyObject) -> NSRect {
        unsafe {
            if let Some(t) = value(el, "translation") {
                let _: () = msg_send![&*t,setBridgeDelegateToken:&*self.token];
            }
            msg_send![el, accessibilityFrame]
        }
    }
}

struct Walk {
    bridge: Bridge,
    seen: HashMap<usize, Obj>,
    frames: HashSet<[i64; 4]>,
    leaves: Vec<NSRect>,
    translations: Obj,
    probes: usize,
}
fn key(r: NSRect) -> [i64; 4] {
    [r.origin.x, r.origin.y, r.size.width, r.size.height].map(|x| x.round() as i64)
}
impl Walk {
    fn probe(&mut self, x: f64, y: f64) -> Option<crate::grid::Hit<Value>> {
        let point = NSPoint::new(x, y);
        if self.bridge.failed()
            || self.seen.len() >= 500
            || self.leaves.iter().any(|r| {
                x >= r.origin.x
                    && x < r.origin.x + r.size.width
                    && y >= r.origin.y
                    && y < r.origin.y + r.size.height
            })
        {
            return None;
        }
        // SAFETY: objectAtPoint takes screen points, display zero and this walk's token.
        self.probes += 1;
        let hit: Option<Obj> = unsafe {
            msg_send![&*self.bridge.translator,objectAtPoint:point,displayId:0u32,bridgeDelegateToken:&*self.bridge.token]
        };
        let hit = hit?;
        // AXP returns distinct wrappers for the same remote element. Test
        // NSObject equality before making another round trip for the frame.
        unsafe {
            let known: Bool = msg_send![&*self.translations,containsObject:&*hit];
            if known.as_bool() {
                return None;
            }
            let _: () = msg_send![&*self.translations,addObject:&*hit];
        }
        let el = self.bridge.element(&hit)?;
        let frame = self.bridge.frame(&el);
        if self.frames.contains(&key(frame)) {
            return None;
        }
        Some(crate::grid::Hit {
            center: [
                frame.origin.x + frame.size.width / 2.,
                frame.origin.y + frame.size.height / 2.,
            ],
            value: self.node(&el, frame, 0)?,
        })
    }

    fn node(&mut self, el: &Obj, frame: NSRect, depth: usize) -> Option<Value> {
        if self.bridge.failed()
            || depth > 80
            || self.seen.len() >= 500
            || self
                .seen
                .insert(Retained::as_ptr(el) as usize, el.clone())
                .is_some()
        {
            return None;
        }
        let role = field(el, "accessibilityRole").unwrap_or_default();
        let kind = role.strip_prefix("AX").unwrap_or(&role);
        let enabled =
            value(el, "accessibilityEnabled").is_none_or(|n| unsafe { msg_send![&*n, boolValue] });
        let mut children = Vec::new();
        if let Some(array) = value(el, "accessibilityChildren") {
            for child in items(&array) {
                if self.seen.len() >= 500 {
                    break;
                }
                if let Some(node) = self.node(&child, self.bridge.frame(&child), depth + 1) {
                    children.push(node)
                }
            }
        }
        self.frames.insert(key(frame));
        if children.is_empty()
            && crate::grid::compact_leaf(frame.size.width, frame.size.height)
            && matches!(
                kind,
                "Button" | "StaticText" | "TextField" | "Switch" | "Image" | "Key" | "Link"
            )
        {
            self.leaves.push(frame);
        }
        Some(json!({
            "type":kind,"AXUniqueId":field(el,"accessibilityIdentifier"),
            "AXLabel":field(el,"accessibilityLabel"),"AXValue":field(el,"accessibilityValue"),
            "role_description":field(el,"accessibilityRoleDescription").unwrap_or_default(),
            "frame":{"x":frame.origin.x,"y":frame.origin.y,"width":frame.size.width,"height":frame.size.height},
            "enabled":enabled,"children":children
        }))
    }
}

pub(super) fn snapshot(
    device: &Obj,
    deadline: Instant,
    query: Query,
    cancelled: impl Fn() -> bool,
) -> Result<Sample> {
    let start = Instant::now();
    // While an app is starting, the translator can expose a placeholder
    // without screen bounds. Only retry this read, never any preceding input.
    let mut delay = Duration::from_millis(50);
    let (bridge, element, bounds) = loop {
        let bridge = Bridge::new(device, deadline)?;
        let translation: Option<Obj> = unsafe {
            msg_send![&*bridge.translator,frontmostApplicationWithDisplayId:0u32,bridgeDelegateToken:&*bridge.token]
        };
        if let Some(element) = translation.and_then(|t| bridge.element(&t)) {
            let bounds = bridge.frame(&element);
            if !bridge.failed() && bounds.size.width > 0. && bounds.size.height > 0. {
                break (bridge, element, bounds);
            }
        }
        drop(bridge);
        ensure!(!cancelled(), "AX cancelled");
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        ensure!(
            !remaining.is_zero(),
            "no frontmost application with valid AX bounds"
        );
        std::thread::sleep(delay.min(remaining));
        ensure!(
            remaining > delay && !cancelled(),
            "no frontmost application with valid AX bounds"
        );
        delay = (delay * 2).min(Duration::from_millis(250));
    };
    let mut walk = Walk {
        bridge,
        seen: HashMap::new(),
        frames: HashSet::new(),
        leaves: vec![],
        probes: 0,
        translations: unsafe { msg_send![class!(NSMutableSet), new] },
    };
    let mut root = walk.node(&element, bounds, 0).context("missing AX root")?;
    ensure!(
        !walk.bridge.failed(),
        "incomplete AX observation: simulator did not reply"
    );
    if let Query::Presence(id) = &query {
        // Use the normalizer's exact filtering and generated paths. Full-screen
        // wrappers must never satisfy an assertion that a regular read rejects.
        let tree = driver::normalize_ref(std::slice::from_ref(&root))?;
        if tree["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|el| el["id"] == *id)
        {
            return Ok(Sample {
                snapshot: tree,
                probes: 0,
                walk: start.elapsed(),
                grid: Duration::ZERO,
            });
        }
    }
    let elapsed = start.elapsed();
    let grid = Instant::now();
    let full = matches!(query, Query::Exhaustive);
    let extra = crate::grid::discover(bounds.size.width, bounds.size.height, full, |x, y| {
        if cancelled() {
            return None;
        }
        walk.probe(bounds.origin.x + x, bounds.origin.y + y)
    });
    root["children"].as_array_mut().unwrap().extend(extra);
    ensure!(
        !walk.bridge.failed(),
        "incomplete AX observation: simulator did not reply"
    );
    Ok(Sample {
        snapshot: driver::normalize_ref(&[root])?,
        probes: walk.probes,
        walk: elapsed,
        grid: grid.elapsed(),
    })
}
