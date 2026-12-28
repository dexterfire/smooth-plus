//! Where the islands of one screen go.
use crate::state::State;
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{Bar, BarAlign, BarMode, Corner, Edge, Island};
use smooth_core::layout::{fit_apps, grow, Item, Placed};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// Height of the continuous edge-to-edge bar in `BarMode::Full`.
pub const FULL_BAR_H: f32 = 52.0;

/// Distance between the bar islands and the screen edge in DIP.
pub fn edge_margin(st: &State) -> f32 {
    if st.cfg.bar.mode == BarMode::Full {
        0.0
    } else {
        st.cfg.bar.edge_offset.clamp(Bar::EDGE_OFFSET_MIN, Bar::EDGE_OFFSET_MAX)
    }
}

/// The reserved strip height kept free for the bar on this screen.
pub fn strip(st: &State) -> f32 {
    if st.cfg.bar.mode == BarMode::Full {
        FULL_BAR_H
    } else {
        bar::PILL_H + edge_margin(st) + 4.0
    }
}

/// Clearance between the bar and floating popovers above it.
pub fn dock_gap(_st: &State) -> f32 {
    10.0
}

/// Whether an island stands outside the unified `BarMode::Dock` plate (corner-anchored, grown, or detached ShowDesktop).
pub fn outside_dock(st: &State, places: &[(Island, Rect)], i: Island, r: Rect, grown: Option<(Island, (f32, f32))>) -> bool {
    if st.cfg.bar.anchors.contains_key(&i) || grown.is_some_and(|(g, _)| g == i) {
        return true;
    }
    if i == Island::ShowDesktop {
        let max_other = places.iter().filter(|(k, _)| *k != Island::ShowDesktop && !st.cfg.bar.anchors.contains_key(k)).map(|(_, o)| o.right()).fold(0.0f32, f32::max);
        if max_other > 0.0 && r.x > max_other + GAP + 2.0 {
            return true;
        }
    }
    false
}

/// Unified glass plate behind the bar when `BarMode::Dock` or `BarMode::Full` is active.
pub fn bar_plate(st: &State, ctx: Ctx, places: &[(Island, Rect)], grown: Option<(Island, (f32, f32))>) -> Option<(Rect, f32)> {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    match st.cfg.bar.mode {
        BarMode::Islands => None,
        BarMode::Full => {
            let y = if bottom { ctx.h - FULL_BAR_H } else { 0.0 };
            Some((rect(0.0, y, ctx.w, FULL_BAR_H), 0.0))
        }
        BarMode::Dock => {
            let mut min_x = f32::MAX;
            let mut max_x = f32::MIN;
            let mut min_y = f32::MAX;
            let mut max_y = f32::MIN;
            for (i, r) in places {
                if outside_dock(st, places, *i, *r, grown) {
                    continue;
                }
                min_x = min_x.min(r.x);
                max_x = max_x.max(r.right());
                min_y = min_y.min(r.y);
                max_y = max_y.max(r.bottom());
            }
            if min_x >= max_x {
                return None;
            }
            let x = (min_x - 7.0).max(2.0);
            let right = (max_x + 7.0).min(ctx.w - 2.0);
            let y = (min_y - 4.0).max(0.0);
            let bot = (max_y + 4.0).min(ctx.h);
            let r = rect(x, y, (right - x).max(1.0), (bot - y).max(1.0));
            let rad = crate::views::dock_radius(r.h, st.cfg.look.skin);
            Some((r, rad))
        }
    }
}

/// Place one row within `left..right` according to `align`, never overlapping its items.
fn row_aligned<K: Copy>(items: &[Item<K>], left: f32, right: f32, gap: f32, align: BarAlign) -> Vec<Placed<K>> {
    if items.is_empty() {
        return vec![];
    }
    let total = items.iter().map(|i| i.w + gap).sum::<f32>() - gap;
    let max_x = (right - total).max(left);
    let mut x = match align {
        BarAlign::Left => left,
        BarAlign::Center => ((left + right - total) / 2.0).round().clamp(left, max_x),
        BarAlign::Right => max_x,
    };
    let mut out = Vec::with_capacity(items.len());
    for i in items {
        out.push(Placed { kind: i.kind, x: x.round(), w: i.w });
        x += i.w + gap;
    }
    out
}

/// Space needed by the islands on one side of `Apps`, including the gap between them and `Apps`.
fn side_need(side: &[Item<Island>], gap: f32) -> f32 {
    if side.is_empty() {
        0.0
    } else {
        side.iter().map(|i| i.w + gap).sum()
    }
}

/// Smoothly compress the islands on one side of `Apps` until they fit in `avail`.
fn compress_side(side: &mut [Item<Island>], avail: f32, gap: f32, st: &State, sh: &Shared, ctx: &mut Ctx) {
    if side_need(side, gap) <= avail {
        return;
    }
    // Pass 1: gently narrow the pill's text first (keeping text visible).
    if let Some(k) = side.iter().position(|i| i.kind == Island::Pill) {
        let excess = side_need(side, gap) - avail;
        if excess > 0.0 {
            ctx.pill_max = (side[k].w - excess).max(120.0);
            side[k].w = bar::size(st, sh, *ctx, Island::Pill).0;
        }
    }
    if side_need(side, gap) <= avail {
        return;
    }
    // Pass 2: compact side widgets (level 1: trim weekday/sparkline/secondary text; level 2: minimal).
    for level in [1u8, 2u8] {
        for k in 0..side.len() {
            if side_need(side, gap) <= avail {
                return;
            }
            let kind = side[k].kind;
            if matches!(kind, Island::Status | Island::Cpu | Island::Memory | Island::Disk | Island::Github | Island::Wallpaper) {
                ctx.set_compact(kind, level);
                side[k].w = bar::size(st, sh, *ctx, kind).0;
            }
        }
        // Between level 1 and level 2, allow the pill to shrink further (down to compact icon).
        if level == 1 && side_need(side, gap) > avail {
            if let Some(k) = side.iter().position(|i| i.kind == Island::Pill) {
                let excess = side_need(side, gap) - avail;
                if excess > 0.0 {
                    ctx.pill_max = (side[k].w - excess).max(46.0);
                    side[k].w = bar::size(st, sh, *ctx, Island::Pill).0;
                }
            }
        }
    }
}

/// Split items into a left corner group, a middle row, and a right corner group.
/// Anchored islands stay pinned to their corner and never move with the middle row.
fn split_anchors(st: &State, items: Vec<Item<Island>>) -> (Vec<Item<Island>>, Vec<Item<Island>>, Vec<Item<Island>>) {
    if st.cfg.bar.anchors.is_empty() {
        return (vec![], items, vec![]);
    }
    let order = &st.cfg.bar.order;
    let mut left = vec![];
    let mut right = vec![];
    let mut middle = vec![];
    for i in items {
        match st.cfg.bar.anchors.get(&i.kind) {
            Some(Corner::Left) => left.push(i),
            Some(Corner::Right) => right.push(i),
            None => middle.push(i),
        }
    }
    let by_row = |a: &Item<Island>, b: &Item<Island>| order.iter().position(|o| *o == a.kind).cmp(&order.iter().position(|o| *o == b.kind));
    left.sort_by(by_row);
    right.sort_by(by_row);
    (left, middle, right)
}

fn pin_corner(items: &[Item<Island>], width: f32, gap: f32, right: bool) -> Vec<Placed<Island>> {
    let total: f32 = items.iter().map(|i| i.w + gap).sum::<f32>() - gap;
    let mut x = if right { (width - MARGIN - total).max(MARGIN) } else { MARGIN };
    items.iter().map(|i| {
        let p = Placed { kind: i.kind, x, w: i.w };
        x += i.w + gap;
        p
    }).collect()
}

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    ctx.pill_max = 0.0;
    ctx.compact = 0;
    let order = &st.cfg.bar.order;
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    let mut items: Vec<_> = order.iter().map(|i| Item { kind: *i, w: if *i == Island::Apps { 0.0 } else { bar::size(st, sh, *ctx, *i).0 } }).collect();
    // Keep the user's position in the order even when all favourite apps are closed.
    items.retain(|i| i.kind != Island::Tray || i.w > 0.0);
    let (left_anchor, mut items, right_anchor) = split_anchors(st, items);
    let left_pinned = pin_corner(&left_anchor, ctx.w, GAP, false);
    let right_pinned = pin_corner(&right_anchor, ctx.w, GAP, true);
    let left_width = left_pinned.last().map(|p| p.x + p.w + GAP).unwrap_or(MARGIN);
    let right_start = right_pinned.first().map(|p| p.x - GAP).unwrap_or(ctx.w - MARGIN);
    let room = (right_start - left_width).max(0.0);
    // The apps take what the others leave.
    let n = st.tasks_on(ctx.monitor).len();
    loop {
        let others: f32 = items.iter().filter(|i| i.kind != Island::Apps).map(|i| i.w + GAP).sum();
        let (least, free) = (10.0 + bar::SLOT, room - others);
        ctx.apps = fit_apps(n, bar::SLOT, least, free);
        if ctx.apps >= n.min(4) && free >= least {
            break;
        }
        // Too tight: apps matter more than the widgets, and those furthest from the pill go first.
        let far = |i: &Item<Island>| order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid);
        let Some(out) = items.iter().filter(|i| !i.kind.fixed()).max_by_key(|i| far(i)).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = bar::size(st, sh, *ctx, Island::Apps).0;
    }
    // At the end of the row, the button for the desktop goes to the corner, where Windows has its own. The rest stays in the middle.
    let corner = if right_anchor.is_empty() {
        items.pop_if(|i| i.kind == Island::ShowDesktop).map(|i| Placed { kind: i.kind, x: (ctx.w - MARGIN - i.w).floor(), w: i.w })
    } else {
        None
    };
    let left_anchor_end = left_pinned.last().map(|p| p.x + p.w);
    let right_anchor_start = right_pinned.first().map(|p| p.x).or_else(|| corner.map(|c| c.x));
    let right_limit = corner.map_or(right_start, |c| c.x - GAP);
    let mut placed = if st.cfg.bar.start_centered && items.iter().any(|i| i.kind == Island::Apps) {
        let at = items.iter().position(|i| i.kind == Island::Apps).unwrap();
        let cx = ctx.w / 2.0;
        let apps_w = items[at].w;
        let avail_left = (cx - apps_w / 2.0 - left_width).max(0.0);
        let avail_right = (right_limit - (cx + apps_w / 2.0)).max(0.0);
        compress_side(&mut items[..at], avail_left, GAP, st, sh, ctx);
        compress_side(&mut items[at + 1..], avail_right, GAP, st, sh, ctx);
        // If even after compressing the tight side Apps cannot stay centred, shrink Apps symmetrically so it stays centred without overlapping.
        let left_need = side_need(&items[..at], GAP);
        let right_need = side_need(&items[at + 1..], GAP);
        if cx - apps_w / 2.0 < left_width + left_need || cx + apps_w / 2.0 + right_need > right_limit {
            let sym_room = 2.0 * (cx - left_width - left_need).min(right_limit - cx - right_need);
            let min_apps = 10.0 + bar::SLOT * (n.min(4) as f32 + 1.0);
            if sym_room >= min_apps {
                ctx.apps = fit_apps(n, bar::SLOT, 10.0 + bar::SLOT, sym_room);
                items[at].w = bar::size(st, sh, *ctx, Island::Apps).0;
            }
        }
        centre_apps_island(&items, ctx.w, GAP, left_width, right_limit, left_anchor_end, right_anchor_start)
    } else {
        row_aligned(&items, left_width, right_start, GAP, st.cfg.bar.align)
    };
    let corner = corner.filter(|c| {
        let room = placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x);
        if !room && !st.cfg.bar.start_centered {
            items.push(Item { kind: c.kind, w: c.w });
            placed = row_aligned(&items, left_width, right_start, GAP, st.cfg.bar.align);
        }
        room
    });
    if let Some((i, s)) = grown {
        // A panel stays over its island, and one from the side opens away from the pill.
        let at = order.iter().position(|o| *o == i).unwrap_or(mid);
        let hold = match at.cmp(&mid) {
            Ordering::Less => 1.0,
            Ordering::Equal => 0.5,
            Ordering::Greater => 0.0,
        };
        if left_pinned.is_empty() && right_pinned.is_empty() {
            placed = grow(&placed, i, s.0, hold, ctx.w, GAP, MARGIN);
        } else {
            let shift = left_width - MARGIN;
            let shifted: Vec<_> = placed.iter().map(|p| Placed { x: p.x - shift, ..*p }).collect();
            let span = (right_start - left_width + 2.0 * MARGIN).max(s.0 + 2.0 * MARGIN);
            placed = grow(&shifted, i, s.0, hold, span, GAP, MARGIN)
                .into_iter()
                .map(|p| Placed { x: p.x + shift, ..p })
                .collect();
        }
    }
    // Like everything next to a panel, it leaves when there is no room for both.
    placed.extend(corner.filter(|c| placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x)));
    placed.extend(left_pinned);
    placed.extend(right_pinned);
    // Keep the reading order of the bar stable for rendering and hit testing.
    placed.sort_by_key(|p| order.iter().position(|o| *o == p.kind).unwrap_or(usize::MAX));
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let em = edge_margin(st);
    let full = st.cfg.bar.mode == BarMode::Full;
    let lift = (em / 6.0).min(1.0);
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::pill_height(st),
            _ => bar::H,
        };
        let y = if full {
            let center_y = if bottom { ctx.h - FULL_BAR_H / 2.0 } else { FULL_BAR_H / 2.0 };
            if bottom {
                center_y + rest / 2.0 - h
            } else {
                center_y - rest / 2.0
            }
        } else {
            let extra = ((bar::PILL_H - rest) / 2.0) * lift;
            if bottom {
                ctx.h - em - extra - h
            } else {
                em + extra
            }
        };
        // Panels grow away from the edge.
        (p.kind, rect(p.x, y.round(), p.w, h))
    };
    placed.into_iter().map(place).collect()
}

/// Place `Apps` at the centre of the screen (clamped only if needed to guarantee zero overlap)
/// and pack neighbouring islands cleanly on either side. When a side sits in a narrow corridor
/// between `Apps` and a corner-pinned island, distribute gaps evenly so spacing stays symmetric.
fn centre_apps_island(
    items: &[Item<Island>],
    width: f32,
    gap: f32,
    left: f32,
    right: f32,
    left_anchor_end: Option<f32>,
    right_anchor_start: Option<f32>,
) -> Vec<Placed<Island>> {
    let Some(at) = items.iter().position(|p| p.kind == Island::Apps) else {
        return row_aligned(items, left, right, gap, BarAlign::Center);
    };
    let apps = items[at];
    let left_need = side_need(&items[..at], gap);
    let right_need = side_need(&items[at + 1..], gap);
    let min_x = left + left_need;
    let max_x = right - right_need - apps.w;
    if min_x > max_x {
        // Extreme narrow screen: pack left-to-right from `left` without ever overlapping.
        return row_aligned(items, left, right, gap, BarAlign::Left);
    }
    let target = (width / 2.0 - apps.w / 2.0).clamp(min_x, max_x).round();
    let mut out = vec![Placed { kind: apps.kind, x: target, w: apps.w }; items.len()];
    // Left of Apps: equalize gaps if sitting in a tight corridor beside a left-anchored group.
    if at > 0 {
        let sum_w: f32 = items[..at].iter().map(|i| i.w).sum();
        let even_gap = left_anchor_end.map(|la| (target - la - sum_w) / (at as f32 + 1.0)).filter(|&g| g >= gap && g <= 72.0);
        if let (Some(la), Some(g)) = (left_anchor_end, even_gap) {
            let mut x = la + g;
            for k in 0..at {
                out[k] = Placed { kind: items[k].kind, x: x.round(), w: items[k].w };
                x += items[k].w + g;
            }
        } else {
            let mut x = target - gap;
            for k in (0..at).rev() {
                x -= items[k].w;
                out[k] = Placed { kind: items[k].kind, x: x.round(), w: items[k].w };
                x -= gap;
            }
        }
    }
    // Right of Apps: equalize gaps if sitting in a tight corridor beside a right-anchored group.
    let rn = items.len().saturating_sub(at + 1);
    if rn > 0 {
        let sum_w: f32 = items[at + 1..].iter().map(|i| i.w).sum();
        let even_gap = right_anchor_start.map(|ra| (ra - (target + apps.w) - sum_w) / (rn as f32 + 1.0)).filter(|&g| g >= gap && g <= 72.0);
        if let Some(g) = even_gap {
            let mut x = target + apps.w + g;
            for k in at + 1..items.len() {
                out[k] = Placed { kind: items[k].kind, x: x.round(), w: items[k].w };
                x += items[k].w + g;
            }
        } else {
            let mut x = target + apps.w + gap;
            for k in at + 1..items.len() {
                out[k] = Placed { kind: items[k].kind, x: x.round(), w: items[k].w };
                x += items[k].w + gap;
            }
        }
    }
    out
}

/// Keep the whole row clear, even when a notification makes the pill taller.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    let gap = dock_gap(st) + if st.cfg.bar.magnify { 6.0 } else { 0.0 };
    let bar_h = if st.cfg.bar.mode == BarMode::Full { FULL_BAR_H } else { edge_margin(st) + bar::pill_height(st) };
    let inset = bar_h + gap;
    let w = size.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
    let h = size.1.min((ctx.h - inset - MARGIN).max(1.0));
    let x = (from.cx() - w / 2.0).clamp(MARGIN, (ctx.w - w - MARGIN).max(MARGIN));
    let y = if st.cfg.bar.edge == Edge::Bottom { ctx.h - inset - h } else { inset };
    rect(x, y, w, h)
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let em = edge_margin(st);
    let bottom = if st.cfg.bar.mode == BarMode::Full { ctx.h - FULL_BAR_H } else { ctx.h - em - bar::PILL_H };
    let top_edge = if st.cfg.bar.mode == BarMode::Full { FULL_BAR_H } else { em + bar::PILL_H };
    let y = if st.cfg.bar.edge == Edge::Bottom { from.y.min(bottom + 3.0) - gap - s.1 } else { from.bottom().max(top_edge - 3.0) + gap };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let s_h = strip(st);
    if if bottom { y > ctx.h - s_h } else { y < s_h } {
        return above(st, ctx, rect(x, if bottom { ctx.h - s_h } else { s_h }, 0.0, 0.0), s, dock_gap(st));
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx::new(0, 0, w, h), State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn popovers_clear_the_bar_on_both_edges() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (_, island) in &row {
                            match edge {
                                Edge::Bottom => assert!(r.bottom() + 10.0 <= island.y),
                                Edge::Top => assert!(r.y >= island.bottom() + 10.0),
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        let before = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.order.push(Island::ShowDesktop);
        let mut after = islands(&st, &sh, &mut ctx, None);
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        assert_eq!(after, before, "the others do not make room for it");
        // It gives way to a panel that needs its place.
        for (w, stays) in [(300.0, true), (1500.0, false)] {
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
            assert_eq!(v.iter().any(|(i, _)| *i == Island::ShowDesktop), stays);
        }
        // Anywhere else, and without room to stand apart, it is one of the row.
        st.cfg.bar.order.rotate_right(1);
        let v = islands(&st, &sh, &mut ctx, None);
        assert_eq!((v[0].0, v[0].1.right() + GAP), (Island::ShowDesktop, v[1].1.x));
        st.cfg.bar.order.rotate_left(1);
        let w = before.last().unwrap().1.right() - before[0].1.x + 2.0 * MARGIN + GAP + bar::H;
        let v = islands(&st, &sh, &mut screen(w, 864.0).0, None);
        assert_eq!(v[v.len() - 2].1.right() + GAP, v[v.len() - 1].1.x);
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        // One that may stand apart from the row has a test of its own.
        st.cfg.bar.order = Island::ALL.iter().copied().filter(|i| *i != Island::ShowDesktop).collect();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn centred_apps_slide_to_the_middle_and_anchored_islands_stay_put() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.anchors.insert(Island::Status, Corner::Left);
        let anchored = islands(&st, &sh, &mut ctx, None);
        let pinned = anchored.iter().find(|(i, _)| *i == Island::Status).unwrap().1;
        assert!((pinned.x - MARGIN).abs() <= 1.0, "anchored island goes to the corner: {pinned:?}");
        st.cfg.bar.start_centered = true;
        let after = islands(&st, &sh, &mut ctx, None);
        let apps = after.iter().find(|(i, _)| *i == Island::Apps).unwrap().1;
        assert!((apps.cx() - 960.0).abs() <= 1.0, "apps in the middle: {apps:?}");
        assert_eq!(after.iter().find(|(i, _)| *i == Island::Status).unwrap().1, pinned, "anchored island does not move");
        // No two islands overlap.
        let mut sorted = after.iter().map(|(_, r)| *r).collect::<Vec<_>>();
        sorted.sort_by(|a, b| a.x.total_cmp(&b.x));
        for pair in sorted.windows(2) {
            assert!(pair[0].right() + 1.0 <= pair[1].x, "{:?} overlaps {:?}", pair[0], pair[1]);
        }
    }
    #[test]
    fn start_centered_compresses_tight_side_and_never_overlaps() {
        let sh = shared();
        for w in [1280.0, 1536.0, 1700.0, 1920.0, 2560.0] {
            let (mut ctx, mut st) = screen(w, 1080.0);
            st.cfg.bar.start_centered = true;
            st.cfg.bar.order = vec![Island::Tray, Island::Status, Island::Pill, Island::Apps, Island::Cpu, Island::Ai, Island::ShowDesktop];
            st.cfg.bar.toggle_tray_pin("app:chat:1");
            let mut icon = smooth_platform::tray::Icon::default();
            icon.pin_key = "app:chat:1".into();
            icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
            st.tray.push(icon);
            // Simulate 18 pinned apps so Apps is genuinely wide.
            st.tasks = (0..18).map(|i| smooth_core::tasks::Task { id: format!("app.{i}"), windows: vec![], pinned: true }).collect();
            let placed = islands(&st, &sh, &mut ctx, None);
            let mut sorted = placed.clone();
            sorted.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
            for pair in sorted.windows(2) {
                assert!(pair[0].1.right() + GAP - 1.0 <= pair[1].1.x, "overlap on {w}: {:?} vs {:?}", pair[0], pair[1]);
            }
            for (i, r) in &sorted {
                assert!(r.x >= MARGIN - 0.5 && r.right() <= w - MARGIN + 0.5, "out of bounds on {w}: {i:?} {r:?}");
            }
            let apps = placed.iter().find(|(i, _)| *i == Island::Apps).unwrap().1;
            assert!((apps.cx() - w / 2.0).abs() <= 1.0, "apps not centred on {w}: {apps:?}");
        }
    }
    #[test]
    fn row_alignment_moves_free_islands_left_and_right() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.align = BarAlign::Left;
        let left = islands(&st, &sh, &mut ctx, None);
        assert!((left[0].1.x - MARGIN).abs() <= 1.0, "{left:?}");
        st.cfg.bar.align = BarAlign::Right;
        let right = islands(&st, &sh, &mut ctx, None);
        assert!((right.last().unwrap().1.right() - (1920.0 - MARGIN)).abs() <= 1.0, "{right:?}");
    }
    #[test]
    fn edge_offset_moves_bar_islands_vertically() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.edge_offset = 0.0;
        let flush = islands(&st, &sh, &mut ctx, None);
        for (_, r) in &flush {
            assert!((r.bottom() - 1080.0).abs() <= 1.0, "flush island should touch bottom edge: {r:?}");
        }
        st.cfg.bar.edge_offset = 24.0;
        let high = islands(&st, &sh, &mut ctx, None);
        assert!(high[0].1.bottom() < flush[0].1.bottom() - 20.0, "{flush:?} vs {high:?}");
    }
    #[test]
    fn bar_plate_covers_dock_and_full_modes() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let places = islands(&st, &sh, &mut ctx, None);
        assert!(bar_plate(&st, ctx, &places, None).is_none());
        st.cfg.bar.mode = BarMode::Dock;
        let (dock, rad) = bar_plate(&st, ctx, &places, None).unwrap();
        assert!(dock.w > 100.0 && dock.w < 1920.0 && rad > 0.0);
        st.cfg.bar.mode = BarMode::Full;
        let full_places = islands(&st, &sh, &mut ctx, None);
        let (full, rad) = bar_plate(&st, ctx, &full_places, None).unwrap();
        assert_eq!((full.x, full.w, full.bottom(), rad), (0.0, 1920.0, 1080.0, 0.0));
    }
    #[test]
    fn corridor_between_apps_and_corner_anchor_has_symmetric_gaps() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1600.0, 1080.0);
        st.cfg.bar.start_centered = true;
        st.cfg.bar.order = vec![Island::Tray, Island::Status, Island::Pill, Island::Apps, Island::Ai, Island::ShowDesktop, Island::Cpu];
        st.cfg.bar.anchors.insert(Island::Status, Corner::Right);
        st.cfg.bar.anchors.insert(Island::ShowDesktop, Corner::Right);
        st.cfg.bar.anchors.insert(Island::Ai, Corner::Left);
        st.tasks = (0..16).map(|i| smooth_core::tasks::Task { id: format!("app.{i}"), windows: vec![], pinned: true }).collect();
        let placed = islands(&st, &sh, &mut ctx, None);
        let apps = placed.iter().find(|(i, _)| *i == Island::Apps).unwrap().1;
        let cpu = placed.iter().find(|(i, _)| *i == Island::Cpu).unwrap().1;
        let status = placed.iter().find(|(i, _)| *i == Island::Status).unwrap().1;
        let gap_left = cpu.x - apps.right();
        let gap_right = status.x - cpu.right();
        assert!((gap_left - gap_right).abs() <= 1.5, "asymmetric gaps: left={gap_left} right={gap_right}");
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
