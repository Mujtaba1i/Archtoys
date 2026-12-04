//! FancyZones' layouts (v1.0.0): a screen cut into zones, kept as a tree of
//! splits so a line between two zones can be dragged and a zone split again.

use serde::{Deserialize, Serialize};

/// A zone, or zones side by side (`across`) or on top of each other, each
/// with its share of the space (the shares add up to 1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Zone,
    Split { across: bool, parts: Vec<(f32, Node)> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub name: String,
    pub root: Node,
    /// pixels between the zones and around them (0: none)
    #[serde(default)]
    pub space: i32,
}

/// Part of the screen, as fractions of it (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A line between two zones: the split it belongs to (its path in the tree)
/// and which two parts it's between (`index` and `index + 1`).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub path: Vec<usize>,
    pub index: usize,
    /// a vertical line (between zones side by side)
    pub vertical: bool,
    /// where it is (x for a vertical line, else y), where it starts and how long it is
    pub at: f32,
    pub start: f32,
    pub len: f32,
}

/// The smallest share a zone keeps when a line is dragged (of the screen).
const MIN: f32 = 0.05;

fn split(across: bool, n: usize) -> Node {
    Node::Split { across, parts: (0..n).map(|_| (1.0 / n as f32, Node::Zone)).collect() }
}

/// The four layouts every screen starts with: Columns (the default), Rows, Main + side, Grid.
pub fn presets() -> Vec<Layout> {
    let layout = |name: &str, root| Layout { name: name.into(), root, space: 0 };
    vec![
        layout("Columns", split(true, 3)),
        layout("Rows", split(false, 3)),
        layout("Main + side", Node::Split { across: true, parts: vec![(2.0 / 3.0, Node::Zone), (1.0 / 3.0, split(false, 2))] }),
        layout("Grid", Node::Split { across: false, parts: vec![(0.5, split(true, 2)), (0.5, split(true, 2))] }),
    ]
}

/// The Snap Assistant's layouts at the top of the screen (mockup 07): always
/// these four, whatever the screens use.
pub fn snap_layouts() -> Vec<Layout> {
    let layout = |name: &str, root| Layout { name: name.into(), root, space: 0 };
    let p = presets();
    vec![layout("Two columns", split(true, 2)), layout("Three columns", split(true, 3)), p[2].clone(), p[3].clone()]
}

impl Layout {
    /// Every zone in order (1, 2, 3 on the screen) with its path in the tree.
    pub fn zones(&self) -> Vec<(Vec<usize>, Rect)> {
        let mut out = Vec::new();
        walk(&self.root, UNIT, 0.0, &mut Vec::new(), &mut |path, node, r| {
            if *node == Node::Zone {
                out.push((path.to_vec(), r));
            }
        });
        out
    }

    pub fn rects(&self) -> Vec<Rect> {
        self.zones().into_iter().map(|(_, r)| r).collect()
    }

    /// The zones in `area` with `gap` between them (none around them), each
    /// split's shares cut from what's left after its gaps, as a CSS grid does.
    pub fn spans(&self, area: Rect, gap: f32) -> Vec<Rect> {
        let mut out = Vec::new();
        walk(&self.root, area, gap, &mut Vec::new(), &mut |_, node, r| {
            if *node == Node::Zone {
                out.push(r);
            }
        });
        out
    }

    /// Each zone as (a, b): its place is `a` times the box plus `b` times the
    /// gap (every edge is linear in both), so a preview of any size and gap
    /// draws it like `spans` would.
    pub fn coefficients(&self) -> Vec<(Rect, Rect)> {
        let a = self.spans(UNIT, 0.0);
        let b = self.spans(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, 1.0);
        a.into_iter().zip(b).collect()
    }

    /// Where windows go on a screen at (sx, sy) sized (sw, sh), in pixels:
    /// `space` around the zones and between them.
    pub fn placed(&self, (sx, sy, sw, sh): (i32, i32, i32, i32), space: i32) -> Vec<(i32, i32, i32, i32)> {
        let g = space.max(0) as f32;
        let area = Rect { x: sx as f32 + g, y: sy as f32 + g, w: sw as f32 - 2.0 * g, h: sh as f32 - 2.0 * g };
        self.spans(area, g)
            .into_iter()
            .map(|r| {
                let (x0, y0) = (r.x.round() as i32, r.y.round() as i32);
                let (x1, y1) = ((r.x + r.w).round() as i32, (r.y + r.h).round() as i32);
                (x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
            })
            .collect()
    }

    /// Every line between two zones, in `area` with `gap` between the zones:
    /// in the middle of the gap, as long as the split it cuts.
    pub fn lines_in(&self, area: Rect, gap: f32) -> Vec<Line> {
        let mut out = Vec::new();
        walk(&self.root, area, gap, &mut Vec::new(), &mut |path, node, r| {
            if let Node::Split { across, parts } = node {
                let (origin, size) = if *across { (r.x, r.w) } else { (r.y, r.h) };
                let free = size - (parts.len() - 1) as f32 * gap;
                let mut at = origin;
                for (i, (share, _)) in parts.iter().enumerate().take(parts.len() - 1) {
                    at += share * free;
                    let mid = at + gap / 2.0;
                    out.push(if *across {
                        Line { path: path.to_vec(), index: i, vertical: true, at: mid, start: r.y, len: r.h }
                    } else {
                        Line { path: path.to_vec(), index: i, vertical: false, at: mid, start: r.x, len: r.w }
                    });
                    at += gap;
                }
            }
        });
        out
    }

    /// Every line between two zones, as fractions of the screen.
    pub fn lines(&self) -> Vec<Line> {
        self.lines_in(UNIT, 0.0)
    }

    /// Moves line `index` of the split at `path` to `to`: the share before it,
    /// as a fraction of its split (0 to 1), as far as the zones on both sides
    /// keep a little room.
    pub fn move_line(&mut self, path: &[usize], index: usize, to: f32) {
        let Some(r) = rect_of(&self.root, path) else { return };
        let Some(Node::Split { across, parts }) = node_mut(&mut self.root, path) else { return };
        if index + 1 >= parts.len() {
            return;
        }
        let size = if *across { r.w } else { r.h };
        let before: f32 = parts[..index].iter().map(|p| p.0).sum();
        let pair = parts[index].0 + parts[index + 1].0;
        let min = (MIN / size).min(pair / 2.0);
        let local = (to - before).clamp(min, pair - min);
        parts[index].0 = local;
        parts[index + 1].0 = pair - local;
    }

    /// Drags line number `line` (as `lines_in` lists them for `area` and
    /// `gap`) so its middle is at `to` (in the area's units).
    pub fn drag_line(&mut self, area: Rect, gap: f32, line: usize, to: f32) {
        let Some(l) = self.lines_in(area, gap).into_iter().nth(line) else { return };
        let mut split = None;
        walk(&self.root, area, gap, &mut Vec::new(), &mut |path, node, r| {
            if let (true, Node::Split { across, parts }) = (path == l.path.as_slice(), node) {
                let (origin, size) = if *across { (r.x, r.w) } else { (r.y, r.h) };
                split = Some((origin, size - (parts.len() - 1) as f32 * gap));
            }
        });
        let Some((origin, free)) = split.filter(|s| s.1 > 0.0) else { return };
        let share = (to - origin - l.index as f32 * gap - gap / 2.0) / free;
        self.move_line(&l.path, l.index, share);
    }

    /// Cuts zone `zone` in two, side by side or top and bottom. A zone that is
    /// already part of a split the same way gets a new neighbour in it instead
    /// (three columns, not two with one cut again).
    pub fn split_zone(&mut self, zone: usize, across: bool) {
        let Some((path, _)) = self.zones().into_iter().nth(zone) else { return };
        if let Some((&last, parent)) = path.split_last() {
            if let Some(Node::Split { across: a, parts }) = node_mut(&mut self.root, parent) {
                if *a == across {
                    let half = parts[last].0 / 2.0;
                    parts[last].0 = half;
                    parts.insert(last + 1, (half, Node::Zone));
                    return;
                }
            }
        }
        if let Some(node) = node_mut(&mut self.root, &path) {
            *node = split(across, 2);
        }
    }

    /// Takes zone `zone` out: its room goes to its neighbour in the same split
    /// (the one before it, or the one after the first). False for the last zone.
    pub fn remove_zone(&mut self, zone: usize) -> bool {
        let Some((path, _)) = self.zones().into_iter().nth(zone) else { return false };
        let Some((&i, parent)) = path.split_last() else { return false };
        let parent = parent.to_vec();
        let Some(Node::Split { parts, .. }) = node_mut(&mut self.root, &parent) else { return false };
        let share = parts.remove(i).0;
        parts[i.saturating_sub(1)].0 += share;
        if parts.len() == 1 {
            let only = parts.remove(0).1;
            if let Some(node) = node_mut(&mut self.root, &parent) {
                *node = only;
            }
        }
        true
    }

    /// Joins two zones next to each other in the same split into one; false
    /// when they aren't (they'd make a shape that isn't a rectangle).
    pub fn merge(&mut self, a: usize, b: usize) -> bool {
        let zones = self.zones();
        let (Some((pa, _)), Some((pb, _))) = (zones.get(a), zones.get(b)) else { return false };
        let (Some((&ia, parent)), Some((&ib, parent_b))) = (pa.split_last(), pb.split_last()) else { return false };
        if parent != parent_b || ia.abs_diff(ib) != 1 {
            return false;
        }
        let parent = parent.to_vec();
        let (keep, gone) = (ia.min(ib), ia.max(ib));
        let Some(Node::Split { parts, .. }) = node_mut(&mut self.root, &parent) else { return false };
        let share = parts.remove(gone).0;
        parts[keep].0 += share;
        if parts.len() == 1 {
            let only = parts.remove(0).1;
            if let Some(node) = node_mut(&mut self.root, &parent) {
                *node = only;
            }
        }
        true
    }
}

const UNIT: Rect = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };

/// Visits every node with its place: a split's parts share what's left of it after `gap` between each two.
fn walk(node: &Node, r: Rect, gap: f32, path: &mut Vec<usize>, f: &mut impl FnMut(&[usize], &Node, Rect)) {
    f(path, node, r);
    if let Node::Split { across, parts } = node {
        let free = (if *across { r.w } else { r.h }) - (parts.len() - 1) as f32 * gap;
        let mut at = if *across { r.x } else { r.y };
        for (i, (share, child)) in parts.iter().enumerate() {
            let len = share * free;
            let cr = if *across { Rect { x: at, y: r.y, w: len, h: r.h } } else { Rect { x: r.x, y: at, w: r.w, h: len } };
            at += len + gap;
            path.push(i);
            walk(child, cr, gap, path, f);
            path.pop();
        }
    }
}

fn rect_of(root: &Node, path: &[usize]) -> Option<Rect> {
    let mut found = None;
    walk(root, UNIT, 0.0, &mut Vec::new(), &mut |p, _, r| {
        if p == path {
            found = Some(r);
        }
    });
    found
}

fn node_mut<'a>(node: &'a mut Node, path: &[usize]) -> Option<&'a mut Node> {
    match path.split_first() {
        None => Some(node),
        Some((&i, rest)) => match node {
            Node::Split { parts, .. } => node_mut(&mut parts.get_mut(i)?.1, rest),
            Node::Zone => None,
        },
    }
}

/// A direction for Win + arrow keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    pub fn parse(text: &str) -> Option<Dir> {
        match text {
            "left" => Some(Dir::Left),
            "right" => Some(Dir::Right),
            "up" => Some(Dir::Up),
            "down" => Some(Dir::Down),
            _ => None,
        }
    }
}

/// Win + arrow keys: the zone a window at `frame` goes to. A window that
/// isn't in a zone yet goes to the one under its middle, one in a zone goes
/// to the nearest zone that way (None: there is none).
pub fn next_zone(zones: &[(i32, i32, i32, i32)], frame: (i32, i32, i32, i32), dir: Dir) -> Option<usize> {
    let mid = |r: (i32, i32, i32, i32)| (r.0 as f32 + r.2 as f32 / 2.0, r.1 as f32 + r.3 as f32 / 2.0);
    // in a zone: its edges within a few pixels (the window manager may round, or keep a size step)
    let fits = |z: &(i32, i32, i32, i32)| {
        (z.0 - frame.0).abs() <= 24 && (z.1 - frame.1).abs() <= 24 && (z.2 - frame.2).abs() <= 48 && (z.3 - frame.3).abs() <= 48
    };
    let (fx, fy) = mid(frame);
    let Some(now) = zones.iter().position(fits) else {
        return zones.iter().position(|z| fx >= z.0 as f32 && fx < (z.0 + z.2) as f32 && fy >= z.1 as f32 && fy < (z.1 + z.3) as f32);
    };
    let (cx, cy) = mid(zones[now]);
    let r = zones[now];
    zones
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != now)
        .filter_map(|(i, z)| {
            let (zx, zy) = mid(*z);
            // that way, and side by side with it (sharing some of the other axis) first
            let (ahead, across, shares) = match dir {
                Dir::Left => (cx - zx, (zy - cy).abs(), z.1 < r.1 + r.3 && z.1 + z.3 > r.1),
                Dir::Right => (zx - cx, (zy - cy).abs(), z.1 < r.1 + r.3 && z.1 + z.3 > r.1),
                Dir::Up => (cy - zy, (zx - cx).abs(), z.0 < r.0 + r.2 && z.0 + z.2 > r.0),
                Dir::Down => (zy - cy, (zx - cx).abs(), z.0 < r.0 + r.2 && z.0 + z.2 > r.0),
            };
            (ahead > 1.0).then_some((i, (!shares, ahead + across / 4.0)))
        })
        .min_by(|a, b| a.1 .0.cmp(&b.1 .0).then(a.1 .1.total_cmp(&b.1 .1)))
        .map(|(i, _)| i)
}

/// The zone a point (fractions of the screen) is in.
pub fn zone_at(rects: &[Rect], x: f32, y: f32) -> Option<usize> {
    rects.iter().position(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn main_and_side_has_three_zones_and_two_lines() {
        let main = &presets()[2];
        let r = main.rects();
        assert_eq!(r.len(), 3);
        assert!(close(r[0].w, 2.0 / 3.0) && close(r[0].h, 1.0));
        assert!(close(r[1].x, 2.0 / 3.0) && close(r[1].h, 0.5));
        assert!(close(r[2].y, 0.5));
        let lines = main.lines();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].vertical && close(lines[0].at, 2.0 / 3.0));
        assert!(!lines[1].vertical && close(lines[1].at, 0.5) && close(lines[1].start, 2.0 / 3.0));
    }

    #[test]
    fn a_line_moves_and_keeps_room_on_both_sides() {
        let mut l = presets()[0].clone();
        l.move_line(&[], 0, 0.5);
        let r = l.rects();
        assert!(close(r[0].w, 0.5) && close(r[1].x, 0.5) && close(r[1].w, 1.0 / 6.0));
        l.move_line(&[], 0, 0.99);
        assert!(close(l.rects()[1].w, MIN));
        // a line inside a split: Main + side's line between 2 and 3
        let mut m = presets()[2].clone();
        m.move_line(&[1], 0, 0.25);
        assert!(close(m.rects()[1].h, 0.25));
    }

    #[test]
    fn splitting_adds_a_neighbour_or_a_new_split() {
        let mut l = presets()[0].clone();
        l.split_zone(1, true);
        assert_eq!(l.rects().len(), 4);
        assert!(close(l.rects()[1].w, 1.0 / 6.0));
        l.split_zone(0, false);
        let r = l.rects();
        assert_eq!(r.len(), 5);
        assert!(close(r[0].h, 0.5) && close(r[1].y, 0.5));
    }

    #[test]
    fn a_deleted_zone_gives_its_room_to_its_neighbour() {
        // Main + side: the big zone, then the side's two
        let mut l = presets()[2].clone();
        assert!(l.remove_zone(2));
        let r = l.rects();
        assert_eq!(r.len(), 2);
        assert!(close(r[1].h, 1.0) && close(r[0].w + r[1].w, 1.0));
        assert!(l.remove_zone(0));
        assert_eq!(l.rects().len(), 1);
        assert!(close(l.rects()[0].w, 1.0) && close(l.rects()[0].h, 1.0));
        // the last one stays
        assert!(!l.remove_zone(0));
    }

    #[test]
    fn only_neighbours_in_one_split_merge() {
        let mut g = presets()[3].clone();
        // 1 and 3 are in different rows
        assert!(!g.merge(0, 2));
        assert!(g.merge(0, 1));
        let r = g.rects();
        assert_eq!(r.len(), 3);
        assert!(close(r[0].w, 1.0) && close(r[0].h, 0.5));
        let mut c = presets()[0].clone();
        assert!(!c.merge(0, 2));
        assert!(c.merge(1, 2) && c.merge(0, 1));
        assert_eq!(c.root, Node::Zone);
    }

    #[test]
    fn points_find_their_zone_and_windows_their_place() {
        let r = presets()[2].rects();
        assert_eq!(zone_at(&r, 0.9, 0.9), Some(2));
        assert_eq!(zone_at(&r, 0.1, 0.9), Some(0));
        let main = &presets()[2];
        assert_eq!(main.placed((0, 0, 2560, 1440), 0), vec![(0, 0, 1707, 1440), (1707, 0, 853, 720), (1707, 720, 853, 720)]);
        // the mockup's numbers with 16px of space: 1675 x 1408 and 837 x 696
        let spaced = main.placed((0, 0, 2560, 1440), 16);
        assert_eq!(spaced[0], (16, 16, 1675, 1408));
        assert_eq!((spaced[1].2, spaced[1].3), (837, 696));
        assert_eq!(spaced[2].1, 16 + 696 + 16);
        assert_eq!(main.placed((2560, 0, 1920, 1080), 0)[1].0, 2560 + 1280);
    }

    #[test]
    fn previews_draw_the_zones_like_the_screen_does() {
        let main = &presets()[2];
        let (w, h, g) = (276.0, 150.0, 6.0);
        let direct = main.spans(Rect { x: 0.0, y: 0.0, w, h }, g);
        for ((a, b), d) in main.coefficients().into_iter().zip(direct) {
            assert!(close(a.x * w + b.x * g, d.x) && close(a.w * w + b.w * g, d.w));
            assert!(close(a.y * h + b.y * g, d.y) && close(a.h * h + b.h * g, d.h));
        }
    }

    #[test]
    fn a_dragged_line_ends_up_under_the_pointer() {
        let mut main = presets()[2].clone();
        let area = Rect { x: 0.0, y: 0.0, w: 1280.0, h: 720.0 };
        main.drag_line(area, 8.0, 0, 640.0);
        assert!(close(main.lines_in(area, 8.0)[0].at, 640.0));
        main.drag_line(area, 8.0, 1, 200.0);
        assert!(close(main.lines_in(area, 8.0)[1].at, 200.0));
    }

    #[test]
    fn win_arrows_step_from_zone_to_zone() {
        let z = presets()[2].placed((0, 0, 2560, 1440), 0);
        // not in a zone: the one under its middle
        assert_eq!(next_zone(&z, (2000, 900, 300, 300), Dir::Left), Some(2));
        // in the big zone (a little off, as window managers leave it)
        assert_eq!(next_zone(&z, (2, 3, 1700, 1430), Dir::Right), Some(1));
        assert_eq!(next_zone(&z, z[0], Dir::Left), None);
        assert_eq!(next_zone(&z, z[1], Dir::Down), Some(2));
        assert_eq!(next_zone(&z, z[2], Dir::Up), Some(1));
        assert_eq!(next_zone(&z, z[2], Dir::Left), Some(0));
        let grid = presets()[3].placed((0, 0, 2000, 1000), 0);
        assert_eq!(next_zone(&grid, grid[0], Dir::Right), Some(1));
        assert_eq!(next_zone(&grid, grid[1], Dir::Down), Some(3));
        assert_eq!(Dir::parse("up"), Some(Dir::Up));
    }

    #[test]
    fn layouts_survive_the_config_file() {
        let all = presets();
        let text = serde_json::to_string(&all).unwrap();
        let back: Vec<Layout> = serde_json::from_str(&text).unwrap();
        assert_eq!(back, all);
    }
}
