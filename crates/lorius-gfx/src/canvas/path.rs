/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use crate::{Point, Rect};

/// How far the straight pieces a curve is drawn as may be from it, in pixels.
pub(super) const TOLERANCE: f32 = 0.05;

/// Lines and curves in points, to [`fill`](crate::Canvas::fill) or
/// [`stroke`](crate::Canvas::stroke). Nothing is drawn of one with a coordinate that is not
/// finite.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path {
    steps: Vec<Step>,
    is_even_odd: bool,
    gradient_box: Option<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Move(Point),
    Line(Point),
    Quad([Point; 2]),
    Curve([Point; 3]),
    Close,
}

impl Step {
    fn points(&self) -> &[Point] {
        match self {
            Self::Move(to) | Self::Line(to) => std::slice::from_ref(to),
            Self::Quad(points) => points,
            Self::Curve(points) => points,
            Self::Close => &[],
        }
    }

    fn points_mut(&mut self) -> &mut [Point] {
        match self {
            Self::Move(to) | Self::Line(to) => std::slice::from_mut(to),
            Self::Quad(points) => points,
            Self::Curve(points) => points,
            Self::Close => &mut [],
        }
    }
}

/// One line of a path in straight pieces, in pixels.
#[derive(Debug, Clone, Default)]
pub(super) struct Polyline {
    pub(super) points: Vec<Vertex>,
    pub(super) is_closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Vertex {
    pub(super) at: [f32; 2],
    /// It lies within a curve, which has no corner there.
    pub(super) is_smooth: bool,
}

impl From<Point> for Path {
    /// Begins at `start`.
    fn from(start: Point) -> Self {
        Self::default().move_to(start)
    }
}

impl Path {
    /// Straight from each point to the next.
    pub fn lines(points: impl IntoIterator<Item = Point>) -> Self {
        points.into_iter().fold(Self::default(), Self::line_to)
    }

    /// A curve through `points`, which go from left to right, as in a graph. Between two of them
    /// it stays between their heights.
    pub fn smooth(points: impl IntoIterator<Item = Point>) -> Self {
        let points: Vec<Point> = points.into_iter().collect();
        let Some(&first) = points.first() else {
            return Self::default();
        };
        let slopes = slopes(&points);
        let pairs = points.windows(2).zip(slopes.windows(2));
        pairs.fold(Self::from(first), |path, (points, slopes)| {
            let (from, to) = (points[0], points[1]);
            let third = (to.x - from.x) / 3.0;
            if third <= 0.0 {
                return path.line_to(to);
            }
            let after = Point {
                x: from.x + third,
                y: from.y + slopes[0] * third,
            };
            let before = Point {
                x: to.x - third,
                y: to.y - slopes[1] * third,
            };
            path.curve_to(after, before, to)
        })
    }

    /// Part of a circle, from one angle to another in degrees clockwise from upward. It goes
    /// counterclockwise if `to` is less than `from`, and is closed if it goes all around.
    pub fn arc(center: Point, radius: f32, from: f32, to: f32) -> Self {
        let arc = Self::default().arc_to(center, radius, from, to);
        if (to - from).abs() >= 360.0 {
            arc.close()
        } else {
            arc
        }
    }

    /// Begins another line at `to`.
    pub fn move_to(self, to: Point) -> Self {
        self.step(Step::Move(to))
    }

    pub fn line_to(self, to: Point) -> Self {
        self.step(Step::Line(to))
    }

    /// A curve that leaves toward `control` and comes from there.
    pub fn quad_to(self, control: Point, to: Point) -> Self {
        self.step(Step::Quad([control, to]))
    }

    /// A curve that leaves toward `first` and comes from `second`.
    pub fn curve_to(self, first: Point, second: Point, to: Point) -> Self {
        self.step(Step::Curve([first, second, to]))
    }

    /// A straight line to the start of what [`arc`](Self::arc) makes, and then that.
    pub fn arc_to(mut self, center: Point, radius: f32, from: f32, to: f32) -> Self {
        let sweep = (to - from).clamp(-360.0, 360.0).to_radians();
        let start = from.to_radians();
        let at = |angle: f32| {
            let (sin, cos) = angle.sin_cos();
            Point {
                x: center.x + radius * sin,
                y: center.y - radius * cos,
            }
        };
        self = self.line_to(at(start));
        let count = (sweep.abs() / std::f32::consts::FRAC_PI_4 - 1e-3).ceil();
        let each = sweep / count.max(1.0);
        let reach = radius * 4.0 / 3.0 * (each / 4.0).tan();
        for i in 0..count as usize {
            let (begin, end) = (start + each * i as f32, start + each * (i + 1) as f32);
            let (from, to) = (at(begin), at(end));
            let along = |point: Point, angle: f32, by: f32| {
                let (sin, cos) = angle.sin_cos();
                Point {
                    x: point.x + cos * by,
                    y: point.y + sin * by,
                }
            };
            self = self.curve_to(along(from, begin, reach), along(to, end, -reach), to);
        }
        self
    }

    /// Goes straight back to where the line began, with a corner there instead of two ends.
    pub fn close(self) -> Self {
        self.step(Step::Close)
    }

    /// Adds the lines of `other`.
    pub fn with(mut self, other: &Path) -> Self {
        self.steps.extend_from_slice(&other.steps);
        self
    }

    /// Leaves out what lies within an even number of its lines when filled, whichever way they
    /// go. Without this, a line within another makes a hole only if it goes the other way
    /// around.
    pub fn even_odd(mut self) -> Self {
        self.is_even_odd = true;
        self
    }

    /// Has gradients run over `rect` instead of the box around the path.
    pub fn gradient_box(mut self, rect: Rect) -> Self {
        self.gradient_box = Some(rect);
        self
    }

    pub fn moved(mut self, by: Point) -> Self {
        for point in self.steps.iter_mut().flat_map(Step::points_mut) {
            point.x += by.x;
            point.y += by.y;
        }
        if let Some(rect) = &mut self.gradient_box {
            rect.x += by.x;
            rect.y += by.y;
        }
        self
    }

    /// Whether filling it covers `point`.
    pub fn contains(&self, point: Point) -> bool {
        let mut winding = 0;
        for [from, to] in self.pieces(true) {
            if (from[1] <= point.y) == (to[1] <= point.y) {
                continue;
            }
            let along = (point.y - from[1]) / (to[1] - from[1]);
            if from[0] + (to[0] - from[0]) * along <= point.x {
                winding += if to[1] > from[1] { 1 } else { -1 };
            }
        }
        if self.is_even_odd {
            winding % 2 != 0
        } else {
            winding != 0
        }
    }

    /// How far `point` is from the nearest of its lines, which have no width here. Infinite if
    /// there are none.
    pub fn distance(&self, point: Point) -> f32 {
        let distances = self.pieces(false).into_iter().map(|[from, to]| {
            let along = [to[0] - from[0], to[1] - from[1]];
            let off = [point.x - from[0], point.y - from[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            let at = match length {
                0.0 => 0.0,
                _ => ((off[0] * along[0] + off[1] * along[1]) / length).clamp(0.0, 1.0),
            };
            (off[0] - along[0] * at).hypot(off[1] - along[1] * at)
        });
        distances.fold(f32::INFINITY, f32::min)
    }

    fn step(mut self, step: Step) -> Self {
        let start = match (step, self.steps.last()) {
            (Step::Move(_), Some(Step::Move(_))) => {
                self.steps.pop();
                None
            }
            (Step::Move(_), _) => None,
            (Step::Close, None | Some(Step::Close)) => return self,
            (Step::Line(to), None) => return self.step(Step::Move(to)),
            (_, None) => step.points().first().copied(),
            (_, Some(Step::Close)) => self.steps.iter().rev().find_map(|step| match step {
                Step::Move(start) => Some(*start),
                _ => None,
            }),
            _ => None,
        };
        self.steps.extend(start.map(Step::Move));
        self.steps.push(step);
        self
    }

    pub(super) fn is_even_odd(&self) -> bool {
        self.is_even_odd
    }

    /// What gradients run over, in points.
    pub(super) fn box_of_gradients(&self) -> Rect {
        self.gradient_box.unwrap_or_else(|| {
            let pieces = self.pieces(false);
            let [left, top, right, bottom] = around(pieces.iter().flatten().copied());
            Rect::new(left, top, right - left, bottom - top)
        })
    }

    /// A box that holds it all, as the left, top, right and bottom, unless there is nothing to
    /// draw.
    pub(super) fn reach(&self) -> Option<[f32; 4]> {
        let points = || self.steps.iter().flat_map(Step::points);
        let is_finite = points().all(|point| point.x.is_finite() && point.y.is_finite());
        (is_finite && !self.steps.is_empty()).then(|| around(points().map(|p| [p.x, p.y])))
    }

    fn pieces(&self, closed: bool) -> Vec<[[f32; 2]; 2]> {
        let mut pieces = Vec::new();
        for line in self.polylines(1.0) {
            let points = &line.points;
            pieces.extend(points.windows(2).map(|pair| [pair[0].at, pair[1].at]));
            if (closed || line.is_closed || points.len() == 1)
                && let (Some(last), Some(first)) = (points.last(), points.first())
            {
                pieces.push([last.at, first.at]);
            }
        }
        pieces
    }

    /// Its lines with something drawn, at `scale` pixels to a point.
    pub(super) fn polylines(&self, scale: f32) -> Vec<Polyline> {
        let pixels = |point: Point| [point.x * scale, point.y * scale];
        let mut lines: Vec<Polyline> = Vec::new();
        let mut line = Polyline::default();
        // One with a start alone has nothing to show.
        let mut has_piece = false;
        for step in &self.steps {
            let from = line.points.last().map_or([0.0; 2], |vertex| vertex.at);
            match *step {
                Step::Move(to) => {
                    let before = std::mem::take(&mut line);
                    if has_piece {
                        lines.push(before);
                    }
                    has_piece = false;
                    line.push(pixels(to), false);
                    continue;
                }
                Step::Line(to) => line.push(pixels(to), false),
                Step::Quad([control, to]) => {
                    let (control, to) = (pixels(control), pixels(to));
                    line.curve(bend(from, control, to), 0.25, to, |t| {
                        let s = 1.0 - t;
                        let mix = |i| s * s * from[i] + 2.0 * s * t * control[i] + t * t * to[i];
                        [mix(0), mix(1)]
                    });
                }
                Step::Curve([first, second, to]) => {
                    let (first, second, to) = (pixels(first), pixels(second), pixels(to));
                    let bend = bend(from, first, second).max(bend(first, second, to));
                    line.curve(bend, 0.75, to, |t| {
                        let s = 1.0 - t;
                        let mix = |i| {
                            s * s * s * from[i]
                                + 3.0 * s * s * t * first[i]
                                + 3.0 * s * t * t * second[i]
                                + t * t * t * to[i]
                        };
                        [mix(0), mix(1)]
                    });
                }
                Step::Close => {
                    if line.points.len() > 1
                        && line.points.last().map(|v| v.at) == line.points.first().map(|v| v.at)
                    {
                        line.points.pop();
                    }
                    line.is_closed = true;
                }
            }
            has_piece = true;
        }
        if has_piece {
            lines.push(line);
        }
        lines
    }
}

impl Polyline {
    fn push(&mut self, at: [f32; 2], is_smooth: bool) {
        self.points.push(Vertex { at, is_smooth });
    }

    /// A curve to `to` through `at` of 0 to 1. `share` of `bend` is how far one straight piece
    /// would be from it.
    fn curve(&mut self, bend: f32, share: f32, to: [f32; 2], at: impl Fn(f32) -> [f32; 2]) {
        const MOST: f32 = 4096.0;
        let count = (bend * share / TOLERANCE).sqrt().ceil().clamp(1.0, MOST);
        for i in 1..count as usize {
            self.push(at(i as f32 / count), true);
        }
        self.push(to, false);
    }
}

fn bend(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])
}

fn around(points: impl Iterator<Item = [f32; 2]>) -> [f32; 4] {
    const NOTHING: [f32; 4] = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    points.fold(NOTHING, |[left, top, right, bottom], [x, y]| {
        [left.min(x), top.min(y), right.max(x), bottom.max(y)]
    })
}

/// The slope at each of `points` with which curves do not go past them (Fritsch and Carlson).
fn slopes(points: &[Point]) -> Vec<f32> {
    let steps: Vec<(f32, f32)> = points
        .windows(2)
        .map(|pair| {
            let width = pair[1].x - pair[0].x;
            let slope = if width > 0.0 {
                (pair[1].y - pair[0].y) / width
            } else {
                0.0
            };
            (width.max(0.0), slope)
        })
        .collect();
    let inner = steps.windows(2).map(|pair| {
        let ((before, a), (after, b)) = (pair[0], pair[1]);
        if a * b <= 0.0 {
            return 0.0;
        }
        let mean = (a * after + b * before) / (before + after);
        a.signum() * mean.abs().min(2.0 * a.abs()).min(2.0 * b.abs())
    });
    let inner: Vec<f32> = inner.collect();
    // At the ends, as much as leaves the curve without a bend there.
    let end = |step: Option<&(f32, f32)>, next: Option<&f32>| match (step, next) {
        (Some((_, slope)), Some(next)) => {
            let free = (3.0 * slope - next) / 2.0;
            if free * slope <= 0.0 {
                0.0
            } else {
                slope.signum() * free.abs().min(3.0 * slope.abs())
            }
        }
        (Some((_, slope)), None) => *slope,
        (None, _) => 0.0,
    };
    let mut slopes = Vec::with_capacity(points.len());
    slopes.push(end(steps.first(), inner.first()));
    slopes.extend_from_slice(&inner);
    slopes.push(end(steps.last(), inner.last()));
    slopes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    fn square(side: f32) -> Path {
        Path::lines([at(0.0, 0.0), at(side, 0.0), at(side, side), at(0.0, side)]).close()
    }

    #[test]
    fn curves_come_near_what_they_stand_for() {
        let circle = Path::arc(at(0.0, 0.0), 50.0, 0.0, 360.0);
        let lines = circle.polylines(4.0);
        assert!(lines.len() == 1 && lines[0].is_closed);
        let points = &lines[0].points;
        for (i, vertex) in points.iter().enumerate() {
            let next = points[(i + 1) % points.len()].at;
            let middle = [
                (vertex.at[0] + next[0]) / 2.0,
                (vertex.at[1] + next[1]) / 2.0,
            ];
            for [x, y] in [vertex.at, middle] {
                let off = x.hypot(y) - 200.0;
                assert!(off.abs() < 2.0 * TOLERANCE, "{off}");
            }
        }
    }

    #[test]
    fn angles_go_clockwise_from_upward() {
        let quarter = &Path::arc(at(10.0, 10.0), 5.0, 0.0, 90.0).polylines(1.0)[0];
        let (first, last) = (quarter.points[0].at, quarter.points.last().unwrap().at);
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4;
        assert!(near(first, [10.0, 5.0]) && near(last, [15.0, 10.0]));
        let back = Path::arc(at(10.0, 10.0), 5.0, 90.0, 0.0);
        assert!(back.distance(at(13.5355, 6.4645)) < 0.1);
    }

    #[test]
    fn what_goes_on_after_a_close_begins_where_that_did() {
        let path = square(4.0).line_to(at(-3.0, 0.0));
        let lines = path.polylines(1.0);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].points[0].at, [0.0, 0.0]);
        assert!(Path::from(at(1.0, 1.0)).polylines(1.0).is_empty());
    }

    #[test]
    fn a_smooth_curve_stays_between_its_points() {
        let heights = [0.0, 10.0, 10.0, 2.0, 3.0, 30.0, 30.0, 0.0];
        let points: Vec<Point> = heights
            .iter()
            .enumerate()
            .map(|(i, y)| at(i as f32 * 10.0, *y))
            .collect();
        let line = &Path::smooth(points.clone()).polylines(1.0)[0];
        for vertex in &line.points {
            let i = ((vertex.at[0] / 10.0) as usize).min(points.len() - 2);
            let (a, b) = (points[i].y, points[i + 1].y);
            let (low, high) = (a.min(b) - 1e-3, a.max(b) + 1e-3);
            assert!((low..=high).contains(&vertex.at[1]), "{:?}", vertex.at);
        }
        assert!(
            points
                .iter()
                .all(|p| Path::smooth(points.clone()).distance(*p) < 1e-3)
        );
        let two = Path::smooth([at(0.0, 0.0), at(10.0, 5.0)]);
        assert!(two.distance(at(5.0, 2.5)) < 1e-3);
        assert_eq!(Path::smooth([]), Path::default());
    }

    #[test]
    fn a_path_tells_what_is_in_it_and_how_far_it_is() {
        let hole = square(4.0).moved(at(3.0, 3.0));
        let both = square(10.0).with(&hole);
        assert!(both.contains(at(5.0, 5.0)) && both.contains(at(1.0, 1.0)));
        let both = both.even_odd();
        assert!(!both.contains(at(5.0, 5.0)) && both.contains(at(1.0, 1.0)));
        assert!(!both.contains(at(-1.0, 5.0)) && !both.contains(at(11.0, 5.0)));
        assert_eq!(both.distance(at(12.0, 5.0)), 2.0);
        assert_eq!(both.distance(at(5.0, 5.0)), 2.0);
        let line = Path::lines([at(0.0, 0.0), at(10.0, 0.0)]);
        assert_eq!(line.distance(at(13.0, 4.0)), 5.0);
        assert_eq!(Path::default().distance(at(0.0, 0.0)), f32::INFINITY);
    }
}
