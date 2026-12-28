/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Elements that are scaled and turned, and the coordinates inside them. What is in one is laid
//! out as if it were neither; only what crosses its edge is converted.

use std::rc::Rc;

use lorius_gfx::{Point, Rect, Size};

use crate::core::component::ViewCx;
use crate::core::element::{Built, Common, Element, Interaction, Kind, Widget, impl_widget};
use crate::core::geometry::{Insets, RectExt, SafeArea};
use crate::core::layout::{Offer, Pass, in_shape};
use crate::core::redraw::Redraw;
use crate::core::safe_area::Reach;
use crate::core::style::{Layout, Look};
use crate::core::tree::{Node, NodeKind, Tree};
use crate::image::{Fit, Placing};

fn is_near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn is_nothing(size: Size) -> bool {
    size.width <= 0.0 || size.height <= 0.0
}

#[derive(Clone)]
pub struct Transformed {
    common: Common,
    look: Look,
    interaction: Interaction,
    transform: Transform,
    fitting: Fitting,
    content: Element,
}

impl_widget!(Transformed);

/// A box around `content` as it is once scaled and then turned, which takes that much room. What
/// is set on the box itself, such as its size or background, is neither.
///
/// Turned by quarters, `content` is offered the room of the box as seen from inside, and fills
/// it. At other angles it is as large as it wants to be, in the middle of the box. To scale it to
/// a box of any size, see [`fit`](Transformed::fit).
pub fn transformed(content: Element) -> Rc<Transformed> {
    Rc::new(Transformed {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        transform: Transform {
            scale: [1.0; 2],
            rotation: 0.0,
        },
        fitting: Fitting {
            fit: None,
            anchor: Point { x: 0.5, y: 0.5 },
        },
        content,
    })
}

impl Transformed {
    pub fn scale(self: Rc<Self>, scale: f32) -> Rc<Self> {
        self.scale_xy(scale, scale)
    }

    /// Across and down, before it is turned. A negative one mirrors it.
    pub fn scale_xy(mut self: Rc<Self>, x: f32, y: f32) -> Rc<Self> {
        Rc::make_mut(&mut self).transform.scale = [x, y];
        self
    }

    /// Clockwise, in degrees.
    pub fn rotate(mut self: Rc<Self>, degrees: f32) -> Rc<Self> {
        Rc::make_mut(&mut self).transform.rotation = degrees;
        self
    }

    /// Lays the content out as large as it wants to be, and then scales it, as `scale` and
    /// `rotate` leave it, to the box. Without a size, the box is as large as that, or as much
    /// smaller in its shape as leaves it room. It shrinks where its parent lacks room, unless
    /// `shrink` says otherwise.
    ///
    /// At angles other than quarters, [`Fit::Stretch`] is as [`Fit::Contain`].
    pub fn fit(mut self: Rc<Self>, fit: Fit) -> Rc<Self> {
        let transformed = Rc::make_mut(&mut self);
        transformed.fitting.fit = Some(fit);
        transformed.common.layout.shrink.get_or_insert(1.0);
        self
    }

    /// With [`fit`](Self::fit), where the content lies in a box it does not fill, or what of it
    /// shows where it goes beyond: from 0 at the left and the top to 1 at the right and the
    /// bottom. Without it, that is the middle.
    pub fn anchor(mut self: Rc<Self>, x: f32, y: f32) -> Rc<Self> {
        Rc::make_mut(&mut self).fitting.anchor = Point { x, y };
        self
    }
}

impl Widget for Transformed {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let kind = Kind::Transformed {
            transform: self.transform,
            fitting: self.fitting,
            content: Rc::clone(&self.content),
        };
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}

/// How what is transformed goes into its box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Fitting {
    fit: Option<Fit>,
    anchor: Point,
}

pub(crate) struct TransformedNode {
    asked: Transform,
    fitting: Fitting,
    /// As of the last layout: `asked` fitted to the box, and how far from the middle of that the
    /// middle of the content is.
    placed: Transform,
    off: Point,
}

impl TransformedNode {
    pub(crate) fn new(asked: Transform, fitting: Fitting) -> Self {
        Self {
            asked,
            fitting,
            placed: asked,
            off: Point::default(),
        }
    }

    pub(crate) fn asked(&self) -> Transform {
        self.asked
    }

    pub(crate) fn is_asked_as(&self, other: &Self) -> bool {
        self.asked == other.asked && self.fitting == other.fitting
    }

    pub(crate) fn fits(&self) -> bool {
        self.fitting.fit.is_some()
    }

    /// Whether the content may be larger than the box, which cuts it off.
    pub(crate) fn goes_beyond(&self) -> bool {
        matches!(self.fitting.fit, Some(Fit::Cover | Fit::Natural))
    }
}

/// Scaled, then turned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Transform {
    pub(crate) scale: [f32; 2],
    /// In degrees, clockwise.
    pub(crate) rotation: f32,
}

impl Transform {
    fn is_identity(&self) -> bool {
        self.scale == [1.0; 2] && self.rotation.rem_euclid(360.0) == 0.0
    }

    /// Whether nothing is left of what it is of.
    fn is_flat(&self) -> bool {
        self.scale.contains(&0.0)
    }

    /// How much larger things get, along the side where they do more.
    pub(crate) fn density(&self) -> f32 {
        self.scale[0].abs().max(self.scale[1].abs())
    }

    fn sin_cos(&self) -> (f32, f32) {
        // The sine and the cosine of a rounded quarter are not quite whole.
        match self.rotation.rem_euclid(360.0) {
            0.0 => (0.0, 1.0),
            90.0 => (1.0, 0.0),
            180.0 => (0.0, -1.0),
            270.0 => (-1.0, 0.0),
            _ => self.rotation.to_radians().sin_cos(),
        }
    }

    /// Whether the sides of a box stay upright and level.
    fn is_upright(&self) -> bool {
        let (sin, cos) = self.sin_cos();
        sin == 0.0 || cos == 0.0
    }

    /// Where `way` from anywhere leads.
    fn way(&self, way: Point) -> Point {
        let (sin, cos) = self.sin_cos();
        let (x, y) = (way.x * self.scale[0], way.y * self.scale[1]);
        Point {
            x: x * cos - y * sin,
            y: x * sin + y * cos,
        }
    }

    fn around(&self, middle: Point) -> Mapping {
        let mapping = Mapping {
            across: self.way(Point { x: 1.0, y: 0.0 }),
            down: self.way(Point { x: 0.0, y: 1.0 }),
            origin: Point::default(),
        };
        let to = mapping.point(middle);
        Mapping {
            origin: Point {
                x: middle.x - to.x,
                y: middle.y - to.y,
            },
            ..mapping
        }
    }

    /// This, scaled further so that something of `size` fits `into` as `fitting` says, and where
    /// that goes.
    fn fitted(&self, size: Size, fitting: Fitting, into: Rect) -> (Self, Rect) {
        let taken = self.room_for(size);
        let fit = match fitting.fit.unwrap_or(Fit::Natural) {
            Fit::Stretch if !self.is_upright() => Fit::Contain,
            _ if is_nothing(taken) => Fit::Natural,
            fit => fit,
        };
        let placing = Placing {
            fit,
            anchor: fitting.anchor,
            pixelated: false,
        };
        let to = placing.place(taken, into);
        if fit == Fit::Natural {
            return (*self, to);
        }
        let ratio = |to: f32, from: f32| {
            let ratio = to / from;
            // What is off by rounding alone is not to be filtered.
            if is_near(ratio, 1.0) { 1.0 } else { ratio }
        };
        let across = ratio(to.width, taken.width);
        let down = match fit {
            Fit::Stretch => ratio(to.height, taken.height),
            _ => across,
        };
        let [x, y] = self.scale;
        let scale = if self.sin_cos().1 == 0.0 {
            [x * down, y * across]
        } else {
            [x * across, y * down]
        };
        (Self { scale, ..*self }, to)
    }

    /// The room that something of `size` takes.
    fn room_for(&self, size: Size) -> Size {
        let whole = Rect::new(0.0, 0.0, size.width, size.height);
        self.around(Point::default()).rect(whole).size()
    }

    /// The sides, seen from inside, of `room` that it fills; `None` where any do.
    fn room_inside(&self, room: Offer) -> Offer {
        if !self.is_upright() {
            return Offer {
                width: None,
                height: None,
                fills_width: false,
            };
        }
        let (sin, _) = self.sin_cos();
        let (width, height) = if sin == 0.0 {
            (room.width, room.height)
        } else {
            (room.height, room.width)
        };
        let before = |side: Option<f32>, scale: f32| {
            let side = side.filter(|_| scale != 0.0);
            side.map(|side| side / scale.abs())
        };
        Offer {
            width: before(width, self.scale[0]),
            height: before(height, self.scale[1]),
            fills_width: room.fills_width && sin == 0.0 && self.scale[0] != 0.0,
        }
    }

    /// What `reach` is seen from inside.
    fn reach_inside(&self, reach: Reach) -> Reach {
        if self.is_identity() || reach == Reach::default() {
            return reach;
        }
        if !self.is_upright() || self.is_flat() {
            return Reach::default();
        }
        let SafeArea { hidden, margin } = reach.area;
        Reach {
            area: SafeArea {
                hidden: self.insets_inside(hidden),
                margin: self.insets_inside(margin),
            },
            ..Reach::default()
        }
    }

    fn insets_inside(&self, of: Insets) -> Insets {
        let side = |x: f32, y: f32| {
            let way = self.way(Point { x, y });
            let side = if way.x.abs() > way.y.abs() {
                if way.x < 0.0 { of.left } else { of.right }
            } else if way.y < 0.0 {
                of.top
            } else {
                of.bottom
            };
            side / way.x.hypot(way.y)
        };
        Insets {
            top: side(0.0, -1.0),
            right: side(1.0, 0.0),
            bottom: side(0.0, 1.0),
            left: side(-1.0, 0.0),
        }
    }
}

/// From the coordinates inside something to those around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mapping {
    /// Where a point further to the right and one further down lead.
    across: Point,
    down: Point,
    origin: Point,
}

impl Mapping {
    pub(crate) const IDENTITY: Self = Self {
        across: Point { x: 1.0, y: 0.0 },
        down: Point { x: 0.0, y: 1.0 },
        origin: Point { x: 0.0, y: 0.0 },
    };

    pub(crate) fn way(&self, way: Point) -> Point {
        Point {
            x: way.x * self.across.x + way.y * self.down.x,
            y: way.x * self.across.y + way.y * self.down.y,
        }
    }

    pub(crate) fn point(&self, point: Point) -> Point {
        let way = self.way(point);
        Point {
            x: way.x + self.origin.x,
            y: way.y + self.origin.y,
        }
    }

    /// The box around what becomes of `rect`.
    pub(crate) fn rect(&self, rect: Rect) -> Rect {
        if *self == Self::IDENTITY {
            return rect;
        }
        let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
        let corners = [
            (rect.x, rect.y),
            (right, rect.y),
            (rect.x, bottom),
            (right, bottom),
        ];
        let corners = corners.map(|(x, y)| self.point(Point { x, y }));
        let least = |a: f32, b: f32| a.min(b);
        let most = |a: f32, b: f32| a.max(b);
        let (xs, ys) = (corners.map(|c| c.x), corners.map(|c| c.y));
        let of = |sides: [f32; 4], pick: fn(f32, f32) -> f32| {
            let [first, rest @ ..] = sides;
            rest.into_iter().fold(first, pick)
        };
        let (left, top) = (of(xs, least), of(ys, least));
        Rect::new(left, top, of(xs, most) - left, of(ys, most) - top)
    }

    fn determinant(&self) -> f32 {
        self.across.x * self.down.y - self.across.y * self.down.x
    }

    /// How much larger things get, on average over both directions.
    pub(crate) fn scale(&self) -> f32 {
        self.determinant().abs().sqrt()
    }

    /// The way back, or the identity where all is on a line and there is none.
    pub(crate) fn inverse(&self) -> Self {
        let determinant = self.determinant();
        if *self == Self::IDENTITY || determinant == 0.0 {
            return Self::IDENTITY;
        }
        let back = Self {
            across: Point {
                x: self.down.y / determinant,
                y: -self.across.y / determinant,
            },
            down: Point {
                x: -self.down.x / determinant,
                y: self.across.x / determinant,
            },
            origin: Point::default(),
        };
        let origin = back.way(self.origin);
        Self {
            origin: Point {
                x: -origin.x,
                y: -origin.y,
            },
            ..back
        }
    }

    /// This, and then `outer`.
    pub(crate) fn then(&self, outer: &Self) -> Self {
        Self {
            across: outer.way(self.across),
            down: outer.way(self.down),
            origin: outer.point(self.origin),
        }
    }

    pub(crate) fn moved(self, by: Point) -> Self {
        Self {
            origin: Point {
                x: self.origin.x + by.x,
                y: self.origin.y + by.y,
            },
            ..self
        }
    }
}

impl Node {
    /// How what is in it is transformed, if it is.
    pub(crate) fn transform(&self) -> Option<Transform> {
        match &self.kind {
            NodeKind::Transformed(node) => Some(node.placed).filter(|t| !t.is_identity()),
            _ => None,
        }
    }

    /// From the coordinates of what is in it to its own.
    pub(crate) fn mapping(&self) -> Mapping {
        match &self.kind {
            NodeKind::Transformed(node) if !node.placed.is_identity() => {
                let middle = self.frame.inset(self.padding).center();
                node.placed.around(Point {
                    x: middle.x + node.off.x,
                    y: middle.y + node.off.y,
                })
            }
            _ => Mapping::IDENTITY,
        }
    }

    /// `point` for what is in it, unless nothing of that is left to be at a point.
    pub(crate) fn point_inside(&self, point: Point) -> Option<Point> {
        match self.transform() {
            None => Some(point),
            Some(transform) if transform.is_flat() => None,
            Some(_) => Some(self.mapping().inverse().point(point)),
        }
    }
}

impl Tree {
    /// The node around node `index` that transforms it, up to the window or popover it is in.
    pub(crate) fn transformer_of(&self, index: usize) -> Option<usize> {
        let mut at = index;
        while !self.is_popover(at) {
            at = self.node(at).parent?;
            if self.node(at).transform().is_some() {
                return Some(at);
            }
        }
        None
    }

    /// From the coordinates that the frame of node `index` is in to those of the window.
    pub(crate) fn mapping_of(&self, index: usize) -> Mapping {
        let mut mapping = Mapping::IDENTITY;
        let mut around = self.transformer_of(index);
        while let Some(at) = around {
            mapping = mapping.then(&self.node(at).mapping());
            around = self.transformer_of(at);
        }
        mapping
    }

    /// The physical pixels per point where node `index` is.
    pub(crate) fn scale_at(&self, index: usize) -> f32 {
        let mut scale = self.metrics.scale;
        let mut around = self.transformer_of(index);
        while let Some(at) = around {
            scale *= self.node(at).transform().map_or(1.0, |t| t.density());
            around = self.transformer_of(at);
        }
        scale
    }

    /// The box in the window around the frame of node `index`.
    pub(crate) fn frame_in_window(&self, index: usize) -> Rect {
        self.mapping_of(index).rect(self.node(index).frame)
    }

    /// `point` of the window in the coordinates that the frame of node `index` is in.
    pub(crate) fn point_at(&self, index: usize, point: Point) -> Point {
        self.mapping_of(index).inverse().point(point)
    }

    /// `way` in the window as seen from node `index`.
    pub(crate) fn way_at(&self, index: usize, way: Point) -> Point {
        self.mapping_of(index).inverse().way(way)
    }

    /// The box around `rect`, which is where node `index` is, in the coordinates of node `other`.
    pub(crate) fn rect_for(&self, other: usize, index: usize, rect: Rect) -> Rect {
        let (from, to) = (self.mapping_of(index), self.mapping_of(other));
        if from == to {
            return rect;
        }
        from.then(&to.inverse()).rect(rect)
    }
}

impl Pass<'_> {
    pub(crate) fn measure_transformed(
        &mut self,
        index: usize,
        transform: Transform,
        room: Offer,
        inner: Reach,
    ) -> Size {
        let Some(&child) = self.tree.node(index).children.first() else {
            return Size::default();
        };
        let offer = transform.room_inside(room);
        let reach = transform.reach_inside(inner);
        let is_level = transform.sin_cos().0 == 0.0;
        transform.room_for(if is_level {
            self.measure(child, offer, reach)
        } else {
            self.measure_alone(child, offer, reach)
        })
    }

    /// The size of what is in node `index` with no limit to its room.
    fn size_to_fit(&mut self, index: usize) -> Size {
        let Some(&child) = self.tree.node(index).children.first() else {
            return Size::default();
        };
        let offer = Offer {
            width: None,
            height: None,
            fills_width: false,
        };
        self.measure_alone(child, offer, Reach::default())
    }

    /// The room for what is fitted to it, where `room` is offered.
    pub(crate) fn measure_fitted(
        &mut self,
        index: usize,
        room: Offer,
        layout: &Layout,
        padding: Insets,
    ) -> Size {
        let size = self.size_to_fit(index);
        let NodeKind::Transformed(node) = &self.tree.node(index).kind else {
            unreachable!("transformed node");
        };
        let taken = node.asked.room_for(size);
        if is_nothing(taken) {
            return taken;
        }
        let size = in_shape(taken, layout, padding);
        if layout.width.is_some() || layout.height.is_some() {
            return size;
        }
        let within = |room: Option<f32>, side: f32| room.map_or(1.0, |room| (room / side).min(1.0));
        let scale = within(room.width, size.width).min(within(room.height, size.height));
        Size {
            width: size.width * scale,
            height: size.height * scale,
        }
    }

    pub(crate) fn place_fitted(&mut self, index: usize, content: Rect) {
        let size = self.size_to_fit(index);
        let middle = content.center();
        let node = self.tree.node_mut(index);
        let child = node.children.first().copied();
        let NodeKind::Transformed(node) = &mut node.kind else {
            unreachable!("transformed node");
        };
        let (placed, to) = node.asked.fitted(size, node.fitting, content);
        let at = to.center();
        let off = Point {
            x: at.x - middle.x,
            y: at.y - middle.y,
        };
        let is_other = node.placed != placed || node.off != off;
        (node.placed, node.off) = (placed, off);
        if is_other {
            // The content may be where and as large as before, seen from inside.
            self.tree.redraw(index, Redraw::CHANGED);
        }
        let frame = if placed.is_identity() {
            to
        } else {
            let (x, y) = (at.x - size.width / 2.0, at.y - size.height / 2.0);
            Rect::new(x, y, size.width, size.height)
        };
        if let Some(child) = child {
            self.place(child, frame, Reach::default());
        }
    }

    pub(crate) fn place_transformed(
        &mut self,
        index: usize,
        transform: Transform,
        content: Rect,
        inner: Reach,
    ) {
        let Some(&child) = self.tree.node(index).children.first() else {
            return;
        };
        let reach = transform.reach_inside(inner);
        let offer = transform.room_inside(Offer::within(content.size()));
        let size = match (offer.width, offer.height) {
            (Some(width), Some(height)) => Size { width, height },
            _ => self.measure(child, offer, reach),
        };
        let middle = content.center();
        let frame = if transform.is_identity() {
            content
        } else {
            let (x, y) = (middle.x - size.width / 2.0, middle.y - size.height / 2.0);
            Rect::new(x, y, size.width, size.height)
        };
        self.place(child, frame, reach);
    }
}
