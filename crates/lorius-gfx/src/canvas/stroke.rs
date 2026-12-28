/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::f32::consts::{PI, TAU};

use super::path::{Polyline, TOLERANCE, Vertex};

/// How many times as long as the line is wide a pointed corner may be.
pub(super) const LONGEST_POINT: f32 = 4.0;
/// Points nearer to each other than this many pixels have no direction to go by.
const SAME: f32 = 1e-3;

/// How to draw the lines of a [`Path`](crate::Path), in points. One thinner than a pixel is
/// drawn a pixel wide and fainter.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    /// Lengths to draw and to leave out in turn, over and over. If there are none, or none is
    /// longer than 0, all is drawn.
    pub dashes: Vec<f32>,
    /// How far into the dashes a line begins.
    pub dash_offset: f32,
}

/// The ends of a line, and of each dash.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cap {
    /// Cut off where the line ends.
    #[default]
    Butt,
    /// Half a circle around the end.
    Round,
    /// As [`Butt`](Self::Butt), but half the width further out.
    Square,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Join {
    /// Pointed, or as [`Bevel`](Self::Bevel) where the point would be more than 4 times as long
    /// as the line is wide.
    #[default]
    Miter,
    Round,
    /// Cut off straight.
    Bevel,
}

impl Stroke {
    pub fn width(width: f32) -> Self {
        Self {
            width,
            cap: Cap::default(),
            join: Join::default(),
            dashes: Vec::new(),
            dash_offset: 0.0,
        }
    }

    pub fn cap(mut self, cap: Cap) -> Self {
        self.cap = cap;
        self
    }

    pub fn join(mut self, join: Join) -> Self {
        self.join = join;
        self
    }

    pub fn dashes(mut self, lengths: impl Into<Vec<f32>>) -> Self {
        self.dashes = lengths.into();
        self
    }

    pub fn dash_offset(mut self, offset: f32) -> Self {
        self.dash_offset = offset;
        self
    }
}

/// Makes outlines to fill, whose windings add up to more than 0 wherever a line is and to 0
/// elsewhere, however the line turns and crosses itself.
pub(super) struct Outliner<'a> {
    half: f32,
    cap: Cap,
    join: Join,
    /// The farthest one straight piece may turn around a circle as wide as the line.
    most_turn: f32,
    left: Vec<[f32; 2]>,
    right: Vec<[f32; 2]>,
    add: &'a mut dyn FnMut(&[[f32; 2]]),
}

fn direction(from: [f32; 2], to: [f32; 2]) -> ([f32; 2], f32) {
    let (x, y) = (to[0] - from[0], to[1] - from[1]);
    let length = x.hypot(y);
    ([x / length, y / length], length)
}

fn left_of(along: [f32; 2]) -> [f32; 2] {
    [along[1], -along[0]]
}

fn off(at: [f32; 2], toward: [f32; 2], by: f32) -> [f32; 2] {
    [at[0] + toward[0] * by, at[1] + toward[1] * by]
}

fn opposite(toward: [f32; 2]) -> [f32; 2] {
    [-toward[0], -toward[1]]
}

impl<'a> Outliner<'a> {
    /// For lines of `width` pixels. `add` gets each outline, which goes back to its first point.
    pub(super) fn new(width: f32, stroke: &Stroke, add: &'a mut dyn FnMut(&[[f32; 2]])) -> Self {
        let half = width / 2.0;
        Self {
            half,
            cap: stroke.cap,
            join: stroke.join,
            most_turn: 2.0 * (1.0 - (TOLERANCE / half).min(1.0)).acos(),
            left: Vec::new(),
            right: Vec::new(),
            add,
        }
    }

    pub(super) fn line(&mut self, line: &Polyline) {
        let mut points = line.points.clone();
        points.dedup_by(|next, before| direction(before.at, next.at).1 < SAME);
        if line.is_closed {
            while let [first, .., last] = &points[..]
                && direction(first.at, last.at).1 < SAME
            {
                points.pop();
            }
        }
        match &points[..] {
            [] => {}
            [only] => self.dot(only.at, [1.0, 0.0]),
            _ => self.sides(&points, line.is_closed && points.len() > 2),
        }
    }

    fn dot(&mut self, at: [f32; 2], along: [f32; 2]) {
        self.left.clear();
        match self.cap {
            Cap::Butt => return,
            Cap::Round => {
                let from = off([0.0; 2], along, self.half);
                self.left.push(off(at, along, self.half));
                arc(at, from, TAU, self.most_turn, &mut self.left);
            }
            Cap::Square => {
                let side = left_of(along);
                for (ahead, aside) in [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                    let corner = off(off(at, along, ahead * self.half), side, aside * self.half);
                    self.left.push(corner);
                }
            }
        }
        (self.add)(&self.left);
    }

    /// Of 2 points or more, each apart from the next.
    fn sides(&mut self, points: &[Vertex], is_closed: bool) {
        self.left.clear();
        self.right.clear();
        let count = points.len();
        let piece = |i: usize| direction(points[i % count].at, points[(i + 1) % count].at);
        let first = piece(0);
        let start = left_of(first.0);
        if !is_closed {
            self.left.push(off(points[0].at, start, self.half));
            self.right.push(off(points[0].at, start, -self.half));
        }
        let mut before = first;
        let corners = if is_closed {
            1..count + 1
        } else {
            1..count - 1
        };
        for i in corners {
            let after = piece(i);
            self.corner(points[i % count], before, after);
            before = after;
        }
        if is_closed {
            (self.add)(&self.left);
            self.right.reverse();
            (self.add)(&self.right);
            return;
        }
        let end = points[count - 1].at;
        let side = left_of(before.0);
        self.left.push(off(end, side, self.half));
        self.right.push(off(end, side, -self.half));
        self.end(end, before.0);
        self.left.extend(self.right.iter().rev());
        self.end(points[0].at, opposite(first.0));
        (self.add)(&self.left);
    }

    /// What is beyond `at`, where a line toward `along` ends.
    fn end(&mut self, at: [f32; 2], along: [f32; 2]) {
        let side = left_of(along);
        match self.cap {
            Cap::Butt => {}
            Cap::Round => {
                let from = off([0.0; 2], side, self.half);
                arc(at, from, PI, self.most_turn, &mut self.left);
            }
            Cap::Square => {
                let beyond = off(at, along, self.half);
                self.left.push(off(beyond, side, self.half));
                self.left.push(off(beyond, side, -self.half));
            }
        }
    }

    fn corner(
        &mut self,
        Vertex { at, is_smooth }: Vertex,
        (from, before): ([f32; 2], f32),
        (to, after): ([f32; 2], f32),
    ) {
        let cross = from[0] * to[1] - from[1] * to[0];
        let dot = from[0] * to[0] + from[1] * to[1];
        let turn = cross.atan2(dot);
        let (outer, inner, sign) = if cross >= 0.0 {
            (&mut self.left, &mut self.right, 1.0)
        } else {
            (&mut self.right, &mut self.left, -1.0)
        };
        let half = sign * self.half;
        let (a, b) = (left_of(from), left_of(to));
        // To where both sides, made longer, meet.
        let point = |half: f32| {
            let by = half / (1.0 + dot);
            [at[0] + (a[0] + b[0]) * by, at[1] + (a[1] + b[1]) * by]
        };
        // Cut short on the inside, it would leave a hole where the pieces are shorter than that.
        let is_short = before.min(after) * dot.max(0.0) < self.half * cross.abs();
        if turn.abs() <= self.most_turn && !is_short {
            outer.push(point(half));
            inner.push(point(-half));
            return;
        }
        outer.push(off(at, a, half));
        if is_smooth || self.join == Join::Round {
            arc(at, off([0.0; 2], a, half), turn, self.most_turn, outer);
        } else if self.join == Join::Miter && 2.0 <= LONGEST_POINT * LONGEST_POINT * (1.0 + dot) {
            outer.push(point(half));
        }
        outer.push(off(at, b, half));
        inner.extend([off(at, a, -half), at, off(at, b, -half)]);
    }

    /// As [`line`](Self::line), for each part of it that `dashes` have, in pixels.
    pub(super) fn dashed(&mut self, line: &Polyline, dashes: &[f32], offset: f32) {
        /// Of more, none could be told from the next.
        const MOST_ROUNDS: f32 = 1e5;
        let mut points = line.points.clone();
        if line.is_closed {
            points.extend(line.points.first());
        }
        let pairs = points.windows(2);
        let length: f32 = pairs.map(|pair| direction(pair[0].at, pair[1].at).1).sum();
        if length > MOST_ROUNDS * dashes.iter().sum::<f32>() {
            return self.line(line);
        }
        let (mut index, mut left) = (0, offset);
        while left > 0.0 && left >= dashes[index] {
            left -= dashes[index];
            index = (index + 1) % dashes.len();
        }
        let mut left = dashes[index] - left;
        let is_drawn = |index: usize| index.is_multiple_of(2);
        let begins_drawn = is_drawn(index);
        let mut parts: Vec<Polyline> = Vec::new();
        let mut part = Polyline::default();
        if let (true, Some(first)) = (begins_drawn, points.first()) {
            part.points.push(*first);
        }
        for pair in points.windows(2) {
            let (from, to) = (pair[0].at, pair[1].at);
            let (along, length) = direction(from, to);
            let mut gone = 0.0;
            while length - gone > left {
                gone += left;
                let at = Vertex {
                    at: off(from, along, gone),
                    is_smooth: false,
                };
                if is_drawn(index) {
                    if part.points.iter().all(|vertex| vertex.at == at.at) {
                        self.dot(at.at, along);
                        part.points.clear();
                    } else {
                        part.points.push(at);
                        parts.push(std::mem::take(&mut part));
                    }
                } else {
                    part.points.push(at);
                }
                index = (index + 1) % dashes.len();
                left = dashes[index];
            }
            left -= length - gone;
            if is_drawn(index) {
                part.points.push(pair[1]);
            }
        }
        let goes_around = line.is_closed && begins_drawn && !part.points.is_empty();
        match parts.first_mut() {
            Some(first) if goes_around => {
                part.points.pop();
                part.points.append(&mut first.points);
                first.points = part.points;
            }
            // Nothing was left out.
            None if goes_around => {
                part.points.pop();
                part.is_closed = true;
                parts.push(part);
            }
            _ => parts.push(part),
        }
        for part in &parts {
            self.line(part);
        }
    }
}

/// `dashes` in pixels, an even number of them, if they leave out anything.
pub(super) fn dashes(stroke: &Stroke, scale: f32) -> Option<(Vec<f32>, f32)> {
    /// Finer ones would show as a gray line at best.
    const LEAST: f32 = 0.05;
    let mut dashes: Vec<f32> = stroke.dashes.iter().map(|d| d.max(0.0) * scale).collect();
    if !dashes.len().is_multiple_of(2) {
        dashes.extend_from_within(..);
    }
    let round: f32 = dashes.iter().sum();
    if !round.is_finite() || round < LEAST {
        return None;
    }
    let offset = (stroke.dash_offset * scale).rem_euclid(round);
    // A tiny one below 0 comes out as the whole round.
    let offset = if offset < round { offset } else { 0.0 };
    Some((dashes, offset))
}

/// The points between the ends of an arc around `center` that begins at `from` from there.
fn arc(center: [f32; 2], from: [f32; 2], turn: f32, most: f32, to: &mut Vec<[f32; 2]>) {
    let count = (turn.abs() / most).ceil().max(1.0);
    for i in 1..count as usize {
        let (sin, cos) = (turn * i as f32 / count).sin_cos();
        to.push([
            center[0] + from[0] * cos - from[1] * sin,
            center[1] + from[0] * sin + from[1] * cos,
        ]);
    }
}
