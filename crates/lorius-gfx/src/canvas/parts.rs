/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Parts of a canvas: to take over into another, put in the place of others, and compare.

use std::ops::{Range, Sub};

use super::instance::{Plain, TileInstance, bytes};
use super::pixels::{around_turned, intersection, union};
use super::tiles::Edge;
use super::{Area, Batch, BatchKind, Canvas, CurrentClip, NONE};
use crate::{Chroma, YuvTextures};

/// In a canvas begun by [`Canvas::clear_within`], the clip all of it is in.
pub(super) const OUTER: u32 = NONE - 1;

/// How much there is on a canvas, so that two of these are the ends of a part of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Position {
    clips: u32,
    shapes: u32,
    gradients: u32,
    sprites: u32,
    tiles: u32,
    edges: u32,
    batches: u32,
}

impl Position {
    fn with(self, other: Self, both: impl Fn(u32, u32) -> u32) -> Self {
        Self {
            clips: both(self.clips, other.clips),
            shapes: both(self.shapes, other.shapes),
            gradients: both(self.gradients, other.gradients),
            sprites: both(self.sprites, other.sprites),
            tiles: both(self.tiles, other.tiles),
            edges: both(self.edges, other.edges),
            batches: both(self.batches, other.batches),
        }
    }

    /// Where this is once a part that began at `from` begins at `to`.
    pub fn moved(self, from: Self, to: Self) -> Self {
        (self - from).with(to, |a, b| a + b)
    }
}

impl Sub for Position {
    type Output = Self;

    fn sub(self, from: Self) -> Self {
        self.with(from, |a, b| a - b)
    }
}

/// A clip of a canvas, with those around it.
#[derive(Debug, Clone, Copy)]
pub struct Clip(u32);

fn range(from: u32, to: u32) -> Range<usize> {
    from as usize..to as usize
}

/// Empties `items`, which keeps its room unless it was far from full.
pub(super) fn empty<T>(items: &mut Vec<T>) {
    const FEW: usize = 1024;
    if items.capacity() > FEW && items.capacity() / 4 > items.len() {
        items.shrink_to(items.len() * 2);
    }
    items.clear();
}

fn same_bytes<T: Plain>(a: &T, b: &T) -> bool {
    bytes(std::slice::from_ref(a)) == bytes(std::slice::from_ref(b))
}

fn same_yuv(a: &YuvTextures, b: &YuvTextures) -> bool {
    let chroma = match (&a.chroma, &b.chroma) {
        (Chroma::CbCr(a), Chroma::CbCr(b)) | (Chroma::CrCb(a), Chroma::CrCb(b)) => a.is_same(b),
        (Chroma::Apart(a, b), Chroma::Apart(c, d)) => a.is_same(c) && b.is_same(d),
        _ => false,
    };
    chroma && a.luma.is_same(&b.luma)
}

type Item<'a> = (&'a Batch, usize);

fn items_of(batches: &[Batch]) -> impl DoubleEndedIterator<Item = Item<'_>> + Clone {
    batches.iter().flat_map(|batch| {
        let items = range(batch.first, batch.first + batch.count);
        items.map(move |at| (batch, at))
    })
}

impl Canvas {
    /// Empties it, to be drawn on anew at `scale`.
    pub fn clear(&mut self, scale: f32) {
        assert!(scale > 0.0);
        self.scale = scale;
        empty(&mut self.clips);
        empty(&mut self.bounds);
        empty(&mut self.shapes);
        empty(&mut self.gradients);
        empty(&mut self.sprites);
        empty(&mut self.tiles);
        empty(&mut self.edges);
        empty(&mut self.batches);
        self.clip = CurrentClip::default();
        self.outer = CurrentClip::default();
        self.reach = None;
        self.is_cut = false;
    }

    /// As [`clear`](Self::clear), for a part to be put into `canvas` inside `clip` of that.
    pub fn clear_within(&mut self, canvas: &Canvas, clip: Clip) {
        self.clear(canvas.scale);
        let bounds = canvas.clip_bounds(clip.0);
        self.outer = CurrentClip {
            index: clip.0,
            bounds,
        };
        self.clip = CurrentClip {
            index: match clip.0 {
                NONE => NONE,
                _ => OUTER,
            },
            bounds,
        };
    }

    /// Where what is drawn next goes. It does not join what is there in a batch.
    pub fn position(&mut self) -> Position {
        self.is_cut = true;
        Position {
            clips: self.clips.len() as u32,
            shapes: self.shapes.len() as u32,
            gradients: self.gradients.len() as u32,
            sprites: self.sprites.len() as u32,
            tiles: self.tiles.len() as u32,
            edges: self.edges.len() as u32,
            batches: self.batches.len() as u32,
        }
    }

    /// The clip that what is drawn next is in.
    pub fn current_clip(&self) -> Clip {
        Clip(self.clip.index)
    }

    /// Whether `clip` of this canvas leaves the same of what is in it as `other` of `before`,
    /// which this may be a part for.
    pub fn is_same_clip(&self, clip: Clip, before: &Canvas, other: Clip) -> bool {
        self.same_clip(clip.0, before, other.0)
    }

    fn same_clip(&self, mut index: u32, before: &Canvas, mut other: u32) -> bool {
        loop {
            if index == OUTER {
                return other == self.outer.index;
            }
            if index == NONE || other == NONE {
                return index == other;
            }
            let (a, b) = (&self.clips[index as usize], &before.clips[other as usize]);
            if a.rect != b.rect || a.radii != b.radii {
                return false;
            }
            (index, other) = (a.parent, b.parent);
        }
    }

    /// Where clip `index` of a part that began at `from`, and is in clip `around`, is once the
    /// part begins at `to`.
    fn moved_clip(index: u32, from: Position, to: Position, around: u32) -> u32 {
        if index == NONE || index == OUTER || index < from.clips {
            around
        } else {
            index - from.clips + to.clips
        }
    }

    /// The clip of the canvas a part went to that `clip` of the part, which began at `from`, is
    /// now that the part begins at `to` in `around`.
    pub fn clip_in(clip: Clip, from: Position, to: Position, around: Clip) -> Clip {
        Clip(Self::moved_clip(clip.0, from, to, around.0))
    }

    /// Draws the part of `other` again. The clip around it must leave the same of it as the one
    /// here.
    pub fn append(&mut self, other: &Canvas, part: Range<Position>) {
        let (from, to) = (part.start, self.position());
        let around = self.clip.index;
        let clip = |index| Self::moved_clip(index, from, to, around);
        let gradient = |index| match index {
            NONE => NONE,
            _ => index - from.gradients + to.gradients,
        };
        let clips = range(from.clips, part.end.clips);
        self.bounds.extend_from_slice(&other.bounds[clips.clone()]);
        self.clips.extend(other.clips[clips].iter().map(|c| {
            let mut c = *c;
            c.parent = clip(c.parent);
            c
        }));
        let gradients = range(from.gradients, part.end.gradients);
        self.gradients
            .extend_from_slice(&other.gradients[gradients]);
        let shapes = range(from.shapes, part.end.shapes);
        self.shapes.extend(other.shapes[shapes].iter().map(|s| {
            let mut s = *s;
            s.clip = clip(s.clip);
            s.fill_gradient = gradient(s.fill_gradient);
            s.border_gradient = gradient(s.border_gradient);
            s
        }));
        let sprites = range(from.sprites, part.end.sprites);
        self.sprites.extend(other.sprites[sprites].iter().map(|s| {
            let mut s = *s;
            s.clip = clip(s.clip);
            s
        }));
        let edges = range(from.edges, part.end.edges);
        self.edges.extend_from_slice(&other.edges[edges]);
        let tiles = range(from.tiles, part.end.tiles);
        self.tiles.extend(other.tiles[tiles].iter().map(|t| {
            let mut t = *t;
            t.clip = clip(t.clip);
            t.fill_gradient = gradient(t.fill_gradient);
            t.first_edge = t.first_edge - from.edges + to.edges;
            t
        }));
        let batches = range(from.batches, part.end.batches);
        for batch in &other.batches[batches] {
            let first = match batch.kind {
                BatchKind::Shapes => batch.first - from.shapes + to.shapes,
                BatchKind::Tiles => batch.first - from.tiles + to.tiles,
                _ => batch.first - from.sprites + to.sprites,
            };
            self.batches.push(Batch {
                kind: batch.kind.clone(),
                first,
                ..*batch
            });
            let reach = |reach| union(reach, batch.reach);
            self.reach = Some(self.reach.map_or(batch.reach, reach));
        }
        self.is_cut = true;
    }

    /// Puts `part`, begun by [`clear_within`](Self::clear_within) for this canvas, in the place
    /// of what is from `at` on and takes as many of each kind.
    pub fn replace(&mut self, at: Position, part: &Canvas) {
        let start = Position::default();
        let around = part.outer.index;
        let clip = |index| Self::moved_clip(index, start, at, around);
        let gradient = |index| match index {
            NONE => NONE,
            _ => index + at.gradients,
        };
        let begin = at.clips as usize;
        for (i, c) in part.clips.iter().enumerate() {
            self.clips[begin + i] = *c;
            self.clips[begin + i].parent = clip(c.parent);
        }
        self.bounds[begin..begin + part.bounds.len()].copy_from_slice(&part.bounds);
        let begin = at.gradients as usize;
        self.gradients[begin..begin + part.gradients.len()].copy_from_slice(&part.gradients);
        for (to, s) in self.shapes[at.shapes as usize..]
            .iter_mut()
            .zip(&part.shapes)
        {
            *to = *s;
            to.clip = clip(s.clip);
            to.fill_gradient = gradient(s.fill_gradient);
            to.border_gradient = gradient(s.border_gradient);
        }
        for (to, s) in self.sprites[at.sprites as usize..]
            .iter_mut()
            .zip(&part.sprites)
        {
            *to = *s;
            to.clip = clip(s.clip);
        }
        let begin = at.edges as usize;
        self.edges[begin..begin + part.edges.len()].copy_from_slice(&part.edges);
        for (to, t) in self.tiles[at.tiles as usize..].iter_mut().zip(&part.tiles) {
            *to = *t;
            to.clip = clip(t.clip);
            to.fill_gradient = gradient(t.fill_gradient);
            to.first_edge = t.first_edge + at.edges;
        }
        for (to, batch) in self.batches[at.batches as usize..]
            .iter_mut()
            .zip(&part.batches)
        {
            let first = match batch.kind {
                BatchKind::Shapes => batch.first + at.shapes,
                BatchKind::Tiles => batch.first + at.tiles,
                _ => batch.first + at.sprites,
            };
            *to = Batch {
                kind: batch.kind.clone(),
                first,
                ..*batch
            };
        }
    }

    fn items(&self, part: Range<Position>) -> impl DoubleEndedIterator<Item = Item<'_>> + Clone {
        items_of(&self.batches[range(part.start.batches, part.end.batches)])
    }

    fn clip_bounds(&self, clip: u32) -> Option<[f32; 4]> {
        match clip {
            NONE => None,
            OUTER => self.outer.bounds,
            _ => Some(self.bounds[clip as usize]),
        }
    }

    /// The pixels item `at` of a batch of `kind` reaches.
    pub(super) fn reach_of(&self, kind: &BatchKind, at: usize) -> [f32; 4] {
        let (rect, clip) = match kind {
            BatchKind::Shapes => (self.shapes[at].rect, self.shapes[at].clip),
            BatchKind::Tiles => (self.tiles[at].rect, self.tiles[at].clip),
            _ => {
                let sprite = &self.sprites[at];
                (around_turned(sprite.rect, sprite.turn), sprite.clip)
            }
        };
        match self.clip_bounds(clip) {
            Some(bounds) => intersection(bounds, rect),
            None => rect,
        }
    }

    pub(super) fn edges_of(&self, tile: &TileInstance) -> &[Edge] {
        &self.edges[range(tile.first_edge, tile.first_edge + tile.edge_count)]
    }

    fn same_gradient(&self, index: u32, before: &Canvas, other: u32) -> bool {
        match (index, other) {
            (NONE, _) | (_, NONE) => index == other,
            _ => same_bytes(
                &self.gradients[index as usize],
                &before.gradients[other as usize],
            ),
        }
    }

    fn same_item(&self, (batch, at): Item, before: &Canvas, (other, from): Item) -> bool {
        let same_kind = match (&batch.kind, &other.kind) {
            (BatchKind::Shapes, BatchKind::Shapes) => {
                let (mut a, mut b) = (self.shapes[at], before.shapes[from]);
                let same = self.same_clip(a.clip, before, b.clip)
                    && self.same_gradient(a.fill_gradient, before, b.fill_gradient)
                    && self.same_gradient(a.border_gradient, before, b.border_gradient);
                for shape in [&mut a, &mut b] {
                    shape.clip = 0;
                    shape.fill_gradient = 0;
                    shape.border_gradient = 0;
                }
                return same && same_bytes(&a, &b);
            }
            (BatchKind::Tiles, BatchKind::Tiles) => {
                let (mut a, mut b) = (self.tiles[at], before.tiles[from]);
                let same = self.same_clip(a.clip, before, b.clip)
                    && self.same_gradient(a.fill_gradient, before, b.fill_gradient)
                    && self.edges_of(&a) == before.edges_of(&b);
                for tile in [&mut a, &mut b] {
                    tile.clip = 0;
                    tile.fill_gradient = 0;
                    tile.first_edge = 0;
                }
                return same && same_bytes(&a, &b);
            }
            (BatchKind::Sprites(a), BatchKind::Sprites(b)) => a.is_same(b),
            (BatchKind::Yuv(a), BatchKind::Yuv(b)) => same_yuv(a, b),
            (BatchKind::Layer(a), BatchKind::Layer(b)) => a.is_same(b),
            _ => false,
        };
        if !same_kind {
            return false;
        }
        let (mut a, mut b) = (self.sprites[at], before.sprites[from]);
        let same = self.same_clip(a.clip, before, b.clip);
        (a.clip, b.clip) = (0, 0);
        same && same_bytes(&a, &b)
    }

    /// Adds to `area` all that `part` reaches.
    pub fn add_reach(&self, part: Range<Position>, area: &mut Area) {
        for (batch, at) in self.items(part) {
            area.add_pixels(self.reach_of(&batch.kind, at));
        }
    }

    /// Adds to `area` where `part` looks other than `old` of `before`, which this may be a part
    /// for. What a texture holds is not compared.
    pub fn add_changes(
        &self,
        part: Range<Position>,
        before: &Canvas,
        old: Range<Position>,
        area: &mut Area,
    ) {
        let (mut new, mut old) = (self.items(part), before.items(old));
        // What is the same at both ends stays, and all between is taken for changed.
        loop {
            let (mut next, mut from) = (new.clone(), old.clone());
            match (next.next(), from.next()) {
                (Some(a), Some(b)) if self.same_item(a, before, b) => (new, old) = (next, from),
                _ => break,
            }
        }
        loop {
            let (mut next, mut from) = (new.clone(), old.clone());
            match (next.next_back(), from.next_back()) {
                (Some(a), Some(b)) if self.same_item(a, before, b) => (new, old) = (next, from),
                _ => break,
            }
        }
        for (batch, at) in new {
            area.add_pixels(self.reach_of(&batch.kind, at));
        }
        for (batch, at) in old {
            area.add_pixels(before.reach_of(&batch.kind, at));
        }
    }

    /// Whether both draw the same, but for what textures hold.
    pub(super) fn is_like(&self, other: &Canvas) -> bool {
        let count = |canvas: &Canvas| {
            let (shapes, tiles) = (canvas.shapes.len(), canvas.tiles.len());
            (shapes, tiles, canvas.sprites.len())
        };
        let mut both = items_of(&self.batches).zip(items_of(&other.batches));
        self.scale == other.scale
            && count(self) == count(other)
            && both.all(|(a, b)| self.same_item(a, other, b))
    }
}
