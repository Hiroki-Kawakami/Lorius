/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What a view says about how elements move.

use std::ops::BitOr;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Border, Color, Fill, Point, Shadow, Size};

use crate::core::style::{Condition, Look, Visual};

/// How a change speeds up and slows down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Easing {
    Linear,
    In,
    #[default]
    Out,
    InOut,
}

impl Easing {
    fn of(self, t: f32) -> f32 {
        match self {
            Self::Linear => t,
            Self::In => t.powi(3),
            Self::Out => 1.0 - (1.0 - t).powi(3),
            Self::InOut if t < 0.5 => 4.0 * t.powi(3),
            Self::InOut => 1.0 - 4.0 * (1.0 - t).powi(3),
        }
    }
}

/// How long a change takes, and how it goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Motion {
    pub duration: Duration,
    pub easing: Easing,
}

impl Motion {
    /// The change shows at once.
    pub const NONE: Self = Self::new(Duration::ZERO);

    /// Slows down toward the end.
    pub const fn new(duration: Duration) -> Self {
        Self {
            duration,
            easing: Easing::Out,
        }
    }

    pub const fn easing(self, easing: Easing) -> Self {
        Self { easing, ..self }
    }

    pub(crate) fn moves(self) -> bool {
        !self.duration.is_zero()
    }
}

/// What a [`transition`] is of. Several are joined with `|`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Animated(u8);

impl Animated {
    /// The background, the border, the color of text, the shadows and the opacity.
    pub const COLOR: Self = Self(1);
    /// Where the element is in the one around it.
    pub const POSITION: Self = Self(2);
    /// The size of the element's box. What is in it is at its new place at once.
    pub const SIZE: Self = Self(4);

    const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for Animated {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// How an element differs from what its view says while it appears, disappears or repeats
/// [`keyframes`]. What is not set stays as the view says. It changes only the picture: the
/// element takes the same room, and the pointer finds it where it is laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pose {
    opacity: Option<f32>,
    scale: Option<f32>,
    rotation: Option<f32>,
    offset: Option<Point>,
    travel: Option<Point>,
    background: Option<Fill>,
    foreground: Option<Color>,
}

impl Pose {
    /// Of the element with all that is in it as one picture, on top of its own opacity.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity);
        self
    }

    /// Around the middle of the element.
    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = Some(scale);
        self
    }

    /// Clockwise around the middle of the element, in degrees.
    pub fn rotate(mut self, degrees: f32) -> Self {
        self.rotation = Some(degrees);
        self
    }

    /// Moves the element to the right and down, in points.
    pub fn offset(mut self, x: f32, y: f32) -> Self {
        self.offset = Some(Point { x, y });
        self
    }

    /// Moves the element to the right and down by a share of the room the one around it leaves:
    /// at 1, one at the start is at the end.
    pub fn travel(mut self, x: f32, y: f32) -> Self {
        self.travel = Some(Point { x, y });
        self
    }

    pub fn background(mut self, fill: impl Into<Fill>) -> Self {
        self.background = Some(fill.into());
        self
    }

    pub fn foreground(mut self, color: Color) -> Self {
        self.foreground = Some(color);
        self
    }
}

/// See [`transition`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transition {
    of: Animated,
    motion: Motion,
}

/// Has `of` go from how it shows to what the view newly says, or to the look of a condition that
/// changed, instead of at once. In [`when`](crate::PaintExt::when), it is for the change into
/// that condition.
pub fn transition(of: Animated, motion: Motion) -> Transition {
    Transition { of, motion }
}

/// See [`appear`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Appear(Entrance);

/// Has the element come out of `pose` when a view places it anew. Without a [`disappear`], it
/// goes back into it when a view no longer places it. Among others like it, a
/// [`key`](crate::ElementExt::key) tells which one is new. An item of a
/// [`collection`](crate::collection) that only scrolls into view is not.
pub fn appear(motion: Motion, pose: impl FnOnce(Pose) -> Pose) -> Appear {
    Appear(Entrance {
        motion,
        pose: pose(Pose::default()),
    })
}

/// See [`disappear`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Disappear(Entrance);

/// Has the element go into `pose` when a view no longer places it. Only its picture stays for
/// that long: it takes no room and no input. With [`Motion::NONE`] it goes at once.
pub fn disappear(motion: Motion, pose: impl FnOnce(Pose) -> Pose) -> Disappear {
    Disappear(Entrance {
        motion,
        pose: pose(Pose::default()),
    })
}

/// A motion between a pose and how the element is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Entrance {
    pub(crate) motion: Motion,
    pub(crate) pose: Pose,
}

/// See [`keyframes`].
#[derive(Debug, Clone, PartialEq)]
pub struct Keyframes {
    duration: Duration,
    /// In order.
    poses: Vec<(f32, Pose)>,
    alternate: bool,
    easing: Easing,
}

/// Has the element go through poses again and again, `duration` for each time, for as long as it
/// shows.
pub fn keyframes(duration: Duration) -> Keyframes {
    Keyframes {
        duration,
        poses: Vec::new(),
        alternate: false,
        easing: Easing::Linear,
    }
}

impl Keyframes {
    /// The pose at `place`, from 0 for the start to 1 for the end.
    pub fn at(mut self, place: f32, pose: impl FnOnce(Pose) -> Pose) -> Self {
        let after = self.poses.partition_point(|(at, _)| *at <= place);
        self.poses.insert(after, (place, pose(Pose::default())));
        self
    }

    /// Goes back the way it came every other time.
    pub fn alternate(mut self) -> Self {
        self.alternate = true;
        self
    }

    /// From each pose to the next. The default is linear.
    pub fn easing(mut self, easing: Easing) -> Self {
        self.easing = easing;
        self
    }

    /// The poses around where it is `since` its start, and how far it is from the first to the
    /// second.
    fn around(&self, since: Duration) -> Option<(Pose, Pose, f32)> {
        let mut at = 0.0;
        if !self.duration.is_zero() {
            let times = since.as_secs_f64() / self.duration.as_secs_f64();
            at = times.fract() as f32;
            if self.alternate && times as u64 % 2 == 1 {
                at = 1.0 - at;
            }
        }
        let next = self.poses.partition_point(|(place, _)| *place <= at);
        let Some(&(to, last)) = self.poses.get(next) else {
            return self.poses.last().map(|&(_, last)| (last, last, 0.0));
        };
        let Some(&(from, first)) = next.checked_sub(1).map(|before| &self.poses[before]) else {
            return Some((last, last, 0.0));
        };
        Some((first, last, self.easing.of((at - from) / (to - from))))
    }
}

mod sealed {
    pub trait Sealed {}
}

/// What [`animate`](crate::PaintExt::animate) takes: a [`transition`], an [`appear`], a
/// [`disappear`] or [`keyframes`].
pub trait Animation: sealed::Sealed {
    #[doc(hidden)]
    fn put(self, look: &mut Look);
}

/// What [`animate`](crate::Visual::animate) takes in the look of a condition: a [`transition`] or
/// [`keyframes`].
///
/// ```
/// use lorius_ui::*;
/// let motion = Motion::NONE;
/// style().when(Condition::HOVERED, |v| v.animate(transition(Animated::COLOR, motion)));
/// ```
///
/// An element does not appear or disappear with a condition.
///
/// ```compile_fail,E0277
/// use lorius_ui::*;
/// let motion = Motion::NONE;
/// style().when(Condition::HOVERED, |v| v.animate(appear(motion, |f| f)));
/// ```
pub trait StateAnimation: Animation {
    #[doc(hidden)]
    fn put_state(self, visual: &mut Visual);
}

impl sealed::Sealed for Transition {}
impl sealed::Sealed for Appear {}
impl sealed::Sealed for Disappear {}
impl sealed::Sealed for Keyframes {}

impl Animation for Transition {
    fn put(self, look: &mut Look) {
        self.put_state(&mut look.own().visual);
    }
}

impl StateAnimation for Transition {
    fn put_state(self, visual: &mut Visual) {
        for (part, motion) in [
            (Animated::COLOR, &mut visual.color_motion),
            (Animated::POSITION, &mut visual.position_motion),
            (Animated::SIZE, &mut visual.size_motion),
        ] {
            if self.of.contains(part) {
                *motion = Some(self.motion);
            }
        }
    }
}

impl Animation for Keyframes {
    fn put(self, look: &mut Look) {
        self.put_state(&mut look.own().visual);
    }
}

impl StateAnimation for Keyframes {
    fn put_state(self, visual: &mut Visual) {
        visual.keyframes = Some(Rc::new(self));
    }
}

impl Animation for Appear {
    fn put(self, look: &mut Look) {
        look.own().appear = Some(self.0);
    }
}

impl Animation for Disappear {
    fn put(self, look: &mut Look) {
        look.own().disappear = Some(self.0);
    }
}

fn between(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// Something on its way from `from` since a moment.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Run<T> {
    pub(crate) from: T,
    pub(crate) since: Duration,
    pub(crate) motion: Motion,
}

impl<T> Run<T> {
    pub(crate) fn is_over(&self, now: Duration) -> bool {
        now.saturating_sub(self.since) >= self.motion.duration
    }

    /// From 0 to 1.
    pub(crate) fn progress(&self, now: Duration) -> f32 {
        if self.is_over(now) {
            return 1.0;
        }
        let since = now.saturating_sub(self.since).as_secs_f32();
        self.motion
            .easing
            .of(since / self.motion.duration.as_secs_f32())
    }
}

/// On the way between a pose, at 0, and how the element is, at 1. The run is from how much of
/// that there was.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Presence {
    pub(crate) run: Run<f32>,
    pub(crate) to: f32,
    pub(crate) pose: Pose,
}

impl Presence {
    pub(crate) fn amount(&self, now: Duration) -> f32 {
        between(self.run.from, self.to, self.run.progress(now))
    }
}

/// How an element shows that moves: its look, and what to do with the picture of it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) visual: Visual,
    pub(crate) offset: Point,
    /// Of its box, if that is not the one it is laid out with.
    pub(crate) size: Option<Size>,
    pub(crate) opacity: f32,
    pub(crate) scale: f32,
    pub(crate) rotation: f32,
}

impl Drawn {
    pub(crate) fn still(visual: Visual) -> Self {
        Self {
            visual,
            offset: Point::default(),
            size: None,
            opacity: 1.0,
            scale: 1.0,
            rotation: 0.0,
        }
    }

    /// Whether it has to be one picture before it is put where it goes.
    pub(crate) fn is_layer(&self) -> bool {
        self.opacity < 1.0 || self.scale != 1.0 || self.rotation != 0.0
    }

    /// Puts what is `t` of the way from `from` to `to` on it. `room` is what the element leaves
    /// free of the one around it, and `foreground` its color of text.
    fn pose(&mut self, (from, to, t): (&Pose, &Pose, f32), room: Size, foreground: Color) {
        let mix = |of: fn(&Pose) -> Option<f32>, rest: f32| {
            between(of(from).unwrap_or(rest), of(to).unwrap_or(rest), t)
        };
        self.opacity *= mix(|p| p.opacity, 1.0);
        self.scale *= mix(|p| p.scale, 1.0);
        self.rotation += mix(|p| p.rotation, 0.0);
        self.offset.x += mix(|p| p.offset.map(|by| by.x), 0.0);
        self.offset.y += mix(|p| p.offset.map(|by| by.y), 0.0);
        self.offset.x += room.width * mix(|p| p.travel.map(|by| by.x), 0.0);
        self.offset.y += room.height * mix(|p| p.travel.map(|by| by.y), 0.0);
        if from.background.is_some() || to.background.is_some() {
            let own = self.visual.background.unwrap_or_default();
            let (from, to) = (from.background, to.background);
            let mixed = from.unwrap_or(own).mix(to.unwrap_or(own), t);
            self.visual.background = Some(mixed);
        }
        if from.foreground.is_some() || to.foreground.is_some() {
            let own = self.visual.foreground.unwrap_or(foreground);
            let (from, to) = (from.foreground, to.foreground);
            self.visual.foreground = Some(from.unwrap_or(own).mix(to.unwrap_or(own), t));
        }
    }
}

/// What a node that moves goes through. What it is compared with is what the view last said.
#[derive(Debug, Clone, Default)]
pub(crate) struct Moving {
    /// Whether the rest is of an earlier time, and not of none.
    pub(crate) placed: bool,
    /// The node it was the mark of.
    pub(crate) marked: Option<usize>,
    pub(crate) condition: Condition,
    pub(crate) visual: Visual,
    /// In the content of the node around it.
    pub(crate) at: Point,
    pub(crate) size: Size,
    /// What the node leaves free of the one around it.
    pub(crate) room: Size,
    pub(crate) color: Option<Run<Visual>>,
    /// From how far off its place.
    pub(crate) position: Option<Run<Point>>,
    pub(crate) resize: Option<Run<Size>>,
    pub(crate) presence: Option<Presence>,
    /// When its keyframes started.
    pub(crate) cycle: Option<Duration>,
    /// It is not just as the view last said.
    pub(crate) shows: bool,
}

impl Moving {
    /// Its look as it shows `now`, on the way to `to`.
    pub(crate) fn visual(&self, now: Duration, to: Visual, foreground: Color) -> Visual {
        match &self.color {
            Some(run) => mix_visuals(&run.from, to, run.progress(now), foreground),
            None => to,
        }
    }

    /// How far off its place it shows.
    pub(crate) fn off(&self, now: Duration) -> Point {
        self.position.map_or(Point::default(), |run| {
            let left = 1.0 - run.progress(now);
            Point {
                x: run.from.x * left,
                y: run.from.y * left,
            }
        })
    }

    pub(crate) fn size(&self, now: Duration) -> Size {
        self.resize.map_or(self.size, |run| {
            let t = run.progress(now);
            Size {
                width: between(run.from.width, self.size.width, t),
                height: between(run.from.height, self.size.height, t),
            }
        })
    }

    /// Ends what is over. Returns whether anything goes on that has an end.
    pub(crate) fn go_on(&mut self, now: Duration) -> bool {
        self.color.take_if(|run| run.is_over(now));
        self.position.take_if(|run| run.is_over(now));
        self.resize.take_if(|run| run.is_over(now));
        // One that goes away is taken with its node.
        self.presence
            .take_if(|presence| presence.to > 0.0 && presence.run.is_over(now));
        self.color.is_some()
            || self.position.is_some()
            || self.resize.is_some()
            || self.presence.is_some()
    }

    pub(crate) fn drawn(&self, now: Duration, visual: Visual, foreground: Color) -> Drawn {
        let keyframes = visual.keyframes.clone();
        let mut drawn = Drawn::still(self.visual(now, visual, foreground));
        drawn.offset = self.off(now);
        drawn.size = self.resize.map(|_| self.size(now));
        if let Some(presence) = &self.presence {
            let around = (&presence.pose, &Pose::default(), presence.amount(now));
            drawn.pose(around, self.room, foreground);
        }
        if let (Some(keyframes), Some(since)) = (keyframes, self.cycle)
            && let Some((from, to, t)) = keyframes.around(now.saturating_sub(since))
        {
            drawn.pose((&from, &to, t), self.room, foreground);
        }
        drawn
    }
}

/// The parts of a look that [`Animated::COLOR`] is of.
pub(crate) fn same_colors(a: &Visual, b: &Visual) -> bool {
    a.background == b.background
        && a.border == b.border
        && a.foreground == b.foreground
        && a.opacity == b.opacity
        && a.shadow == b.shadow
        && a.inner_shadow == b.inner_shadow
}

/// `t` of the way from `from` to `to`, which has all that is not of colors. What only one of them
/// has fades.
fn mix_visuals(from: &Visual, to: Visual, t: f32, foreground: Color) -> Visual {
    let fill = |from: Option<Fill>, to: Option<Fill>| {
        (from != to).then(|| from.unwrap_or_default().mix(to.unwrap_or_default(), t))
    };
    let background = fill(from.background, to.background).or(to.background);
    let border = match (from.border, to.border) {
        (Some(from), Some(to)) => Some(Border {
            fill: from.fill.mix(to.fill, t),
            ..to
        }),
        (Some(from), None) => Some(Border {
            fill: from.fill.fade(1.0 - t),
            ..from
        }),
        (None, Some(to)) => Some(Border {
            fill: to.fill.fade(t),
            ..to
        }),
        (None, None) => None,
    };
    let opacity = (from.opacity != to.opacity)
        .then(|| between(from.opacity.unwrap_or(1.0), to.opacity.unwrap_or(1.0), t));
    let text = (from.foreground != to.foreground).then(|| {
        let of = |color: Option<Color>| color.unwrap_or(foreground);
        of(from.foreground).mix(of(to.foreground), t)
    });
    Visual {
        background,
        border,
        foreground: text.or(to.foreground),
        opacity: opacity.or(to.opacity),
        shadow: mix_shadows(from.shadow, to.shadow, t),
        inner_shadow: mix_shadows(from.inner_shadow, to.inner_shadow, t),
        ..to
    }
}

fn mix_shadows(from: Option<Shadow>, to: Option<Shadow>, t: f32) -> Option<Shadow> {
    let none = |like: Shadow| Shadow {
        color: like.color.alpha(0.0),
        ..like
    };
    let from_one = from.or(to.map(none))?;
    let to_one = to.or(from.map(none))?;
    Some(Shadow {
        offset: Point {
            x: between(from_one.offset.x, to_one.offset.x, t),
            y: between(from_one.offset.y, to_one.offset.y, t),
        },
        blur: between(from_one.blur, to_one.blur, t),
        color: from_one.color.mix(to_one.color, t),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyframes_go_around_or_back() {
        let ms = Duration::from_millis;
        let there = keyframes(ms(100))
            .at(1.0, |f| f.travel(1.0, 0.0))
            .at(0.0, |f| f.travel(0.0, 0.0));
        let at = |keyframes: &Keyframes, time| {
            let (from, to, t) = keyframes.around(ms(time)).unwrap();
            let x = |pose: Pose| pose.travel.unwrap().x;
            between(x(from), x(to), t)
        };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1.0e-4, "{a} is not {b}");
        near(at(&there, 25), 0.25);
        near(at(&there, 125), 0.25);
        let back = there.alternate();
        near(at(&back, 25), 0.25);
        near(at(&back, 125), 0.75);
        near(at(&back, 225), 0.25);
    }

    #[test]
    fn what_only_one_look_has_fades() {
        let red = Color::rgb(0xff0000);
        let from = Visual::default().background(red).border(2.0, red);
        let is_red = |fill: Fill, alpha: f32| {
            let Fill::Solid(Color { r, g, b, a }) = fill else {
                panic!("{fill:?}");
            };
            let off = [r - 1.0, g, b, a - alpha];
            assert!(off.iter().all(|by| by.abs() < 1.0e-4), "{fill:?}");
        };
        let half = mix_visuals(&from, Visual::default().radius(3.0), 0.5, red);
        is_red(half.background.unwrap(), 0.5);
        is_red(half.border.unwrap().fill, 0.5);
        assert_eq!((half.foreground, half.radius.is_some()), (None, true));
        let end = mix_visuals(&from, Visual::default(), 1.0, red);
        is_red(end.border.unwrap().fill, 0.0);
    }
}
