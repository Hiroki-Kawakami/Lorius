/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What a window was last drawn with, by node, and where it changed since.

use std::collections::VecDeque;
use std::ops::Range;

use lorius_gfx::gpu::Commands;
use lorius_gfx::{
    Area, Canvas, Clip, Color, Layer, LayerPlace, LayerStyle, Point, Position, Renderer, Result,
    Size, Texture,
};

use super::{Drawer, Inherited, Painter, draw_rest, visit};
use crate::core::redraw::Redraw;
use crate::core::style::Visual;
use crate::core::tree::{Place, Tree};
use crate::text::{DrawnRow, TextSystem};

/// How many pictures ago a buffer may have been drawn into for its content to be of use.
const PAST: usize = 4;
/// How many records of siblings to look through for one of the same.
const NEAR: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Who {
    Picture,
    Node(Place),
    /// What the function of a canvas draws.
    Content(Place),
    /// What lies over all nodes in their places.
    Rest,
    /// Of selected text, with the line where what is carried would go.
    Handles,
}

/// What a node is drawn by besides itself.
#[derive(Clone, Copy)]
struct Given {
    inherited: Inherited,
    origin: Point,
    size: Size,
    clip: Clip,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Mark {
    at: Position,
    rows: u32,
    layers: u32,
}

fn range(from: u32, to: u32) -> Range<usize> {
    from as usize..to as usize
}

impl Mark {
    /// Where this is once what began at `from` begins at `to`.
    fn moved(self, from: Self, to: Self) -> Self {
        Self {
            at: self.at.moved(from.at, to.at),
            rows: self.rows - from.rows + to.rows,
            layers: self.layers - from.layers + to.layers,
        }
    }
}

/// What a node drew, with those in it, whose records follow.
#[derive(Clone, Copy)]
struct Record {
    who: Who,
    given: Given,
    from: Mark,
    to: Mark,
    /// Of the records of it and those in it.
    count: u32,
    is_layer: bool,
    /// It was taken over from the picture before.
    is_same: bool,
}

/// What the picture in a layer depends on.
#[derive(Clone, PartialEq)]
pub(super) struct LayerKey {
    pub(super) visual: Visual,
    pub(super) size: Option<Size>,
    pub(super) inherited: Inherited,
    pub(super) origin: Point,
    /// How much larger than around it things are drawn in it, if it is of what is transformed.
    pub(super) density: Option<f32>,
}

#[derive(Clone)]
struct KeptLayer {
    key: LayerKey,
    layer: Layer,
}

pub(crate) struct Kept {
    canvas: Canvas,
    records: Vec<Record>,
    rows: Vec<DrawnRow>,
    layers: Vec<KeptLayer>,
}

impl Kept {
    fn new() -> Self {
        Self {
            canvas: Canvas::new(1.0),
            records: Vec::new(),
            rows: Vec::new(),
            layers: Vec::new(),
        }
    }

    fn clear(&mut self, scale: f32) {
        self.canvas.clear(scale);
        if self.records.capacity() / 4 > self.records.len() {
            self.records.shrink_to(self.records.len() * 2);
        }
        self.records.clear();
        self.rows.clear();
        self.layers.clear();
    }

    /// The records right in record `at`.
    fn inside(&self, at: usize) -> impl Iterator<Item = usize> + Clone {
        let end = self.after(at);
        let next = move |&at: &usize| Some(self.after(at)).filter(|&at| at < end);
        std::iter::successors(Some(at + 1).filter(|&at| at < end), next)
    }

    /// The record after `at` and those in it.
    fn after(&self, at: usize) -> usize {
        at + self.records[at].count as usize
    }

    /// Puts `part`, which was drawn in the place of record `at`, there. Returns false when it
    /// does not take the same room.
    fn put(&mut self, at: usize, part: &Kept) -> bool {
        let (old, new) = (self.records[at], &part.records[0]);
        let start = Mark::default();
        if old.count != new.count || old.to != new.to.moved(start, old.from) {
            return false;
        }
        self.canvas.replace(old.from.at, &part.canvas);
        for (to, record) in self.records[at..].iter_mut().zip(&part.records) {
            let clip = record.given.clip;
            *to = Record {
                given: Given {
                    clip: Canvas::clip_in(clip, start.at, old.from.at, old.given.clip),
                    ..record.given
                },
                from: record.from.moved(start, old.from),
                to: record.to.moved(start, old.from),
                ..*record
            };
        }
        self.rows[range(old.from.rows, old.to.rows)].copy_from_slice(&part.rows);
        self.layers[range(old.from.layers, old.to.layers)].clone_from_slice(&part.layers);
        true
    }
}

struct Open {
    record: usize,
    /// The record of the same in the picture before.
    old: Option<usize>,
    /// The record in that to look for the next one from.
    next: usize,
}

/// Records what is drawn, and has what is as in the picture before taken over from that.
pub(super) struct Log {
    old: Option<Kept>,
    /// The record that the first one to be drawn is to be compared with.
    start: usize,
    /// Any node may look different.
    all: bool,
    records: Vec<Record>,
    layers: Vec<KeptLayer>,
    open: Vec<Open>,
}

impl Log {
    /// The record of `who` in the picture before, in the same place.
    fn find(&mut self, who: Who) -> Option<usize> {
        let old = self.old.as_ref()?;
        let Some(open) = self.open.last_mut() else {
            return Some(self.start).filter(|&at| old.records[at].who == who);
        };
        let around = open.old?;
        let end = old.after(around);
        let mut at = open.next;
        for _ in 0..NEAR {
            if at >= end {
                return None;
            }
            if old.records[at].who == who {
                open.next = old.after(at);
                return Some(at);
            }
            at = old.after(at);
        }
        None
    }

    fn mark(&self, canvas: &mut Canvas, text: &mut TextSystem) -> Mark {
        Mark {
            at: canvas.position(),
            rows: text.begin_part() as u32,
            layers: self.layers.len() as u32,
        }
    }

    fn repeat(&mut self, at: usize, canvas: &mut Canvas, text: &mut TextSystem) {
        let to = self.mark(canvas, text);
        let around = canvas.current_clip();
        let Some(old) = &self.old else {
            return;
        };
        let Record { from, to: end, .. } = old.records[at];
        canvas.append(&old.canvas, from.at..end.at);
        text.add_rows(&old.rows[range(from.rows, end.rows)]);
        self.layers
            .extend_from_slice(&old.layers[range(from.layers, end.layers)]);
        let first = self.records.len();
        let moved = old.records[at..old.after(at)].iter().map(|record| Record {
            given: Given {
                clip: Canvas::clip_in(record.given.clip, from.at, to.at, around),
                ..record.given
            },
            from: record.from.moved(from, to),
            to: record.to.moved(from, to),
            is_same: false,
            ..*record
        });
        self.records.extend(moved);
        self.records[first].is_same = true;
        text.begin_part();
    }
}

impl Painter<'_> {
    /// Begins what `who` draws, `size` large. Returns true when it was drawn already, being as in
    /// the picture before, and else is to be followed by [`close`](Self::close).
    pub(super) fn open(
        &mut self,
        who: Who,
        redraw: Redraw,
        inherited: Inherited,
        size: Size,
    ) -> bool {
        let Some(log) = self.log.as_deref_mut() else {
            return false;
        };
        let given = Given {
            inherited,
            origin: self.origin,
            size,
            clip: self.canvas.current_clip(),
        };
        let old = log.find(who);
        let stays = match who {
            Who::Node(_) => redraw == Redraw::NONE && !log.all,
            Who::Content(_) => !redraw.any_of(Redraw::CHANGED | Redraw::RENEWED),
            Who::Picture | Who::Rest | Who::Handles => false,
        };
        if stays
            && let Some((kept, at)) = log.old.as_ref().zip(old)
            && let before = &kept.records[at].given
            && (before.inherited, before.origin, before.size) == (inherited, self.origin, size)
            && self
                .canvas
                .is_same_clip(given.clip, &kept.canvas, before.clip)
        {
            log.repeat(at, self.canvas, self.text);
            return true;
        }
        let from = log.mark(self.canvas, self.text);
        log.open.push(Open {
            record: log.records.len(),
            old,
            next: old.map_or(0, |at| at + 1),
        });
        log.records.push(Record {
            who,
            given,
            from,
            to: from,
            count: 1,
            is_layer: false,
            is_same: false,
        });
        false
    }

    pub(super) fn close(&mut self) {
        let Some(log) = self.log.as_deref_mut() else {
            return;
        };
        let Some(Open { record, .. }) = log.open.pop() else {
            return;
        };
        let to = log.mark(self.canvas, self.text);
        let count = log.records.len() - record;
        log.records[record].to = to;
        log.records[record].count = count as u32;
    }

    /// Draws what `draw` does, which depends on `key`, as one picture changed by `style`. It is
    /// taken over from before unless a `redraw` of more than that is due.
    pub(super) fn layer(
        &mut self,
        style: &LayerStyle,
        key: LayerKey,
        redraw: Redraw,
        draw: impl FnOnce(&mut Painter),
    ) {
        let style = LayerStyle {
            pivot: Point {
                x: style.pivot.x + self.origin.x,
                y: style.pivot.y + self.origin.y,
            },
            ..*style
        };
        let (scale, origin) = (self.scale(), self.origin);
        let put = |canvas: &mut Canvas, layer: &Layer, by| canvas.put_layer(layer, &style, by);
        self.kept_layer(scale, origin, Some(key), redraw, put, draw);
    }

    /// Draws what `draw` does, with `from` at the top left, as one picture that goes to `place`
    /// and is drawn `density` times as fine. With a `key` it is taken over as a
    /// [`layer`](Self::layer) is.
    pub(super) fn transformed(
        &mut self,
        from: Point,
        place: &LayerPlace,
        density: f32,
        key: Option<LayerKey>,
        redraw: Redraw,
        draw: impl FnOnce(&mut Painter),
    ) {
        let place = LayerPlace {
            to: Point {
                x: place.to.x + self.origin.x,
                y: place.to.y + self.origin.y,
            },
            ..*place
        };
        let origin = Point {
            x: -from.x,
            y: -from.y,
        };
        let put = |canvas: &mut Canvas, layer: &Layer, _| canvas.place_layer(layer, &place);
        self.kept_layer(self.scale() * density, origin, key, redraw, put, draw);
    }

    /// Has `put` put what `draw` draws, at `scale` and moved by `origin`, or the same from before
    /// and how many pixels that moved since.
    fn kept_layer(
        &mut self,
        scale: f32,
        origin: Point,
        key: Option<LayerKey>,
        redraw: Redraw,
        put: impl Fn(&mut Canvas, &Layer, [i32; 2]),
        draw: impl FnOnce(&mut Painter),
    ) {
        let mut before = None;
        if let Some(key) = &key
            && let Some(log) = self.log.as_deref_mut()
            && let Some(open) = log.open.last()
        {
            log.records[open.record].is_layer = true;
            let old = log.old.as_ref().zip(open.old);
            before = old.and_then(|(kept, at)| {
                let record = &kept.records[at];
                let first = record.from.layers as usize;
                let layer = record.is_layer.then(|| &kept.layers[first])?;
                Some((layer.clone(), range(record.from.rows, record.to.rows)))
            });
            let stays =
                !log.all && !redraw.any_of(Redraw::WITHIN | Redraw::CHANGED | Redraw::RENEWED);
            if stays
                && let Some((kept, rows)) = &before
                && let Some(by) = kept.key.moved_to(key, scale)
                && let Some(old) = &log.old
            {
                put(self.canvas, &kept.layer, by);
                self.text.add_rows(&old.rows[rows.clone()]);
                log.layers.push(kept.clone());
                return;
            }
        }
        let mut inner = Canvas::new(scale);
        draw(&mut Painter {
            canvas: &mut inner,
            text: self.text,
            device: self.device,
            images: self.images,
            surroundings: self.surroundings,
            showing: self.showing,
            log: None,
            origin,
            opacity: self.opacity,
        });
        let mut layer = Layer::new(inner);
        if !redraw.any_of(Redraw::WITHIN | Redraw::RENEWED)
            && let Some((kept, _)) = before
            && kept.layer.is_like(&layer)
        {
            layer = kept.layer;
        }
        put(self.canvas, &layer, [0, 0]);
        if let Some((log, key)) = self.log.as_deref_mut().zip(key) {
            log.layers.push(KeptLayer { key, layer });
        }
    }
}

impl LayerKey {
    /// How many pixels further `other` is, if that is all they differ in and it is whole ones.
    fn moved_to(&self, other: &Self, scale: f32) -> Option<[i32; 2]> {
        let by = [
            (other.origin.x - self.origin.x) * scale,
            (other.origin.y - self.origin.y) * scale,
        ];
        let whole = by.iter().all(|by| (by - by.round()).abs() < 0.001);
        let alike = whole
            && self.size == other.size
            && self.density == other.density
            && self.inherited == other.inherited
            && self.visual == other.visual;
        alike.then(|| by.map(|by| by.round() as i32))
    }
}

/// Adds to `area` where record `new` of `now` looks other than record `old` of `before`.
fn compare(
    tree: &Tree,
    (now, new): (&Kept, usize),
    (before, old): (&Kept, usize),
    area: &mut Area,
) {
    let (a, b) = (&now.records[new], &before.records[old]);
    if a.is_same {
        return;
    }
    if let Who::Node(place) | Who::Content(place) = a.who
        && tree.redraw_of(place).any_of(Redraw::RENEWED)
    {
        now.canvas.add_reach(a.from.at..a.to.at, area);
        before.canvas.add_reach(b.from.at..b.to.at, area);
        return;
    }

    // What is of the node itself lies before and after what is in it.
    let ends = |kept: &Kept, at: usize| {
        let record = &kept.records[at];
        let (first, last) = (kept.inside(at).next(), kept.inside(at).last());
        let before = first.map_or(record.to.at, |first| kept.records[first].from.at);
        let after = last.map_or(record.to.at, |last| kept.records[last].to.at);
        (record.from.at..before, after..record.to.at)
    };
    let (a_ends, b_ends) = (ends(now, new), ends(before, old));
    let mut both = |a, b| now.canvas.add_changes(a, &before.canvas, b, area);
    both(a_ends.0, b_ends.0);
    both(a_ends.1, b_ends.1);

    let mut olds = before.inside(old).peekable();
    let gone = |at: usize, area: &mut Area| {
        let record = &before.records[at];
        let part = record.from.at..record.to.at;
        before.canvas.add_reach(part, area);
    };
    for at in now.inside(new) {
        let record = &now.records[at];
        let is_it = |&at: &usize| before.records[at].who == record.who;
        if olds.clone().take(NEAR).any(|at| is_it(&at)) {
            while let Some(passed) = olds.next_if(|at| !is_it(at)) {
                gone(passed, area);
            }
            if let Some(old) = olds.next() {
                compare(tree, (now, at), (before, old), area);
            }
        } else {
            let part = record.from.at..record.to.at;
            now.canvas.add_reach(part, area);
        }
    }
    for at in olds {
        gone(at, area);
    }
}

/// What of a tree a picture shows.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Shows {
    pub(crate) root: Option<usize>,
    /// What lies at the top left.
    pub(crate) from: Point,
    pub(crate) size: Size,
    pub(crate) ground: Color,
    pub(crate) is_window: bool,
}

/// Draws over all else in a picture.
pub(crate) type Over<'a> = &'a dyn Fn(&mut Canvas);

pub(crate) struct Picture {
    kept: Option<Kept>,
    shows: Option<Shows>,
    scale: f32,
    /// Where it differs from the one that was shown last.
    changed: Area,
    /// Of the last one that was shown.
    number: u64,
    /// Where each of those shown differs from the one before.
    past: VecDeque<(u64, Area)>,
}

impl Picture {
    pub(crate) fn new() -> Self {
        Self {
            kept: None,
            shows: None,
            scale: 0.0,
            changed: Area::everything(),
            number: 0,
            past: VecDeque::new(),
        }
    }

    /// Lets go of what it was drawn with, which does not show either.
    pub(crate) fn forget(&mut self) {
        *self = Self {
            number: self.number,
            ..Self::new()
        };
    }

    /// Whether it looks different from what was shown last.
    pub(crate) fn is_new(&self) -> bool {
        !self.changed.is_empty()
    }

    pub(crate) fn changed(&self) -> &Area {
        &self.changed
    }

    /// The number of the next one to show.
    pub(crate) fn number(&self) -> u64 {
        self.number + 1
    }

    pub(crate) fn has_shown(&mut self) {
        self.number += 1;
        let changed = std::mem::take(&mut self.changed);
        self.past.push_back((self.number, changed));
        if self.past.len() > PAST {
            self.past.pop_front();
        }
    }

    /// Where the picture with number `held`, or with 0 anything, differs from this one.
    fn since(&self, held: u64) -> Area {
        let oldest = self.past.front().map_or(self.number + 1, |past| past.0);
        if held == 0 || held + 1 < oldest {
            return Area::everything();
        }
        let mut area = self.changed.clone();
        for (_, changed) in self.past.iter().filter(|past| past.0 > held) {
            area.add(changed);
        }
        area
    }

    /// Draws it into `target`, which holds the picture with number `held`.
    pub(crate) fn draw(
        &self,
        renderer: &Renderer,
        commands: &mut Commands,
        target: &Texture,
        held: u64,
    ) -> Result<()> {
        let Some((kept, shows)) = self.kept.as_ref().zip(self.shows) else {
            return Ok(());
        };
        let area = self.since(held);
        renderer.draw_in(&area, commands, target, shows.ground, &kept.canvas)
    }

    /// Brings it up to date with the nodes that are to be drawn again, or with all of them if any
    /// may look different. `spare` is for this to work in.
    pub(crate) fn update(
        &mut self,
        drawer: &mut Drawer,
        shows: &Shows,
        over: Over,
        all: bool,
        spare: &mut Option<Kept>,
    ) {
        let scale = drawer.tree.metrics.scale;
        let before = self.shows.replace(*shows);
        if before.is_none_or(|before| (before.size, before.ground) != (shows.size, shows.ground)) {
            self.changed = Area::everything();
        }
        let is_scaled = std::mem::replace(&mut self.scale, scale) != scale;
        let old = self.kept.take();
        let old = old.filter(|kept| !is_scaled && drawer.text.keep_rows(&kept.rows));
        let mut work = spare.take().unwrap_or_else(Kept::new);
        let is_moved = before != self.shows;
        let mut before = None;
        if let Some(old) = old {
            let (old, rest, done) = if all || is_moved {
                (old, work, false)
            } else {
                self.patch(drawer, shows, over, old, work)
            };
            if done {
                self.kept = Some(old);
                *spare = Some(rest);
                return;
            }
            before = Some((old, 0, all));
            work = rest;
        } else {
            self.changed = Area::everything();
        }
        work.clear(scale);
        let tree = drawer.tree;
        let draw = |painter: &mut Painter| draw_whole(tree, shows, over, painter);
        let (kept, old) = record(drawer, work, before, draw);
        if let Some(mut old) = old {
            compare(tree, (&kept, 0), (&old, 0), &mut self.changed);
            old.clear(scale);
            *spare = Some(old);
        }
        self.kept = Some(kept);
    }

    /// Draws only the nodes that are to be, each in its place in `kept`. Returns false when one
    /// of them does not fit in there any more.
    fn patch(
        &mut self,
        drawer: &mut Drawer,
        shows: &Shows,
        over: Over,
        mut kept: Kept,
        mut work: Kept,
    ) -> (Kept, Kept, bool) {
        let tree = drawer.tree;
        let mut due = Vec::new();
        find_due(tree, &kept, 0, &mut due);
        for at in due {
            let Record { who, given, .. } = kept.records[at];
            work.canvas.clear_within(&kept.canvas, given.clip);
            let draw = |painter: &mut Painter| {
                painter.origin = given.origin;
                match who {
                    Who::Node(place) => {
                        if let Some(index) = tree.placed_at(place) {
                            visit(tree, index, painter, given.inherited);
                        }
                    }
                    _ => draw_rest(tree, shows, over, painter),
                }
            };
            let before = Some((kept, at, false));
            let (part, old) = record(drawer, work, before, draw);
            kept = old.expect("given above");
            let fits = !part.records.is_empty() && {
                compare(tree, (&part, 0), (&kept, at), &mut self.changed);
                kept.put(at, &part)
            };
            work = part;
            work.clear(self.scale);
            if !fits {
                return (kept, work, false);
            }
        }
        (kept, work, true)
    }
}

/// Adds the records in record `at` that are to be drawn again to `due`.
fn find_due(tree: &Tree, kept: &Kept, at: usize, due: &mut Vec<usize>) {
    for at in kept.inside(at) {
        let record = &kept.records[at];
        let place = match record.who {
            Who::Node(place) => place,
            Who::Rest => {
                due.push(at);
                continue;
            }
            Who::Picture | Who::Content(_) | Who::Handles => continue,
        };
        let redraw = tree.redraw_of(place);
        let within = redraw.any_of(Redraw::WITHIN);
        if redraw.is_own() || within && record.is_layer {
            due.push(at);
        } else if within {
            find_due(tree, kept, at, due);
        }
    }
}

fn draw_whole(tree: &Tree, shows: &Shows, over: Over, painter: &mut Painter) {
    let from = Inherited::outermost(tree);
    painter.origin = Point {
        x: -shows.from.x,
        y: -shows.from.y,
    };
    painter.open(Who::Picture, Redraw::NONE, from, shows.size);
    if let Some(root) = shows.root {
        visit(tree, root, painter, from);
    }
    draw_rest(tree, shows, over, painter);
    painter.close();
}

/// Has `draw` draw on what is in `into`, which is empty. With another picture, a record of it that
/// is to be drawn again, and whether any node may look different, what stays is taken over from
/// that, which is then returned.
fn record(
    drawer: &mut Drawer,
    mut into: Kept,
    before: Option<(Kept, usize, bool)>,
    draw: impl FnOnce(&mut Painter),
) -> (Kept, Option<Kept>) {
    let (old, start, all) = match before {
        Some((old, start, all)) => (Some(old), start, all),
        None => (None, 0, true),
    };
    drawer.text.swap_rows(&mut into.rows);
    let mut log = Log {
        old,
        start,
        all,
        records: std::mem::take(&mut into.records),
        layers: std::mem::take(&mut into.layers),
        open: Vec::new(),
    };
    drawer.paint(&mut into.canvas, Some(&mut log), draw);
    drawer.text.swap_rows(&mut into.rows);
    into.records = log.records;
    into.layers = log.layers;
    (into, log.old)
}
