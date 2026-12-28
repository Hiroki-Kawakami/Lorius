/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The bars of scrollers: when they show, where they are and what the pointer does to them.

use std::time::Duration;

use lorius_gfx::{Corners, Point, Rect, Size};

use crate::core::geometry::{Insets, RectExt};
use crate::core::redraw::Redraw;
use crate::core::style::Direction;
use crate::core::tree::Tree;
use crate::platform::Pointer;

/// How long bars show after their scroller moved, before they fade out.
const SHOWN: Duration = Duration::from_millis(1000);
const FADE: Duration = Duration::from_millis(300);
/// Across a bar, the room it takes and where the pointer reaches it.
const GUTTER: f32 = 12.0;
const THICKNESS: f32 = 6.0;
/// Between a bar and the ends of its view.
const MARGIN: f32 = 3.0;
/// Between a bar and a round corner it goes into.
const CORNER_GAP: f32 = 1.0;
const SHORTEST: f32 = 24.0;
/// Along the bar.
const BUTTON: f32 = 12.0;
/// Between a button and the track.
const BUTTON_GAP: f32 = 1.25;
/// Before what the pointer holds down is done again, and between the times after that.
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(60);

/// When the bars of a scroller show, where it has more than shows at once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scrollbars {
    /// All the time, beside the content, which leaves them room.
    Always,
    /// While the pointer is in the scroller, and while it scrolls.
    Hover,
    /// While it scrolls.
    #[default]
    Scrolling,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarPart {
    ButtonBack,
    TrackBack,
    Thumb,
    TrackForward,
    ButtonForward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BarSpot {
    pub(crate) node: usize,
    direction: Direction,
    part: BarPart,
}

/// A bar that a button of the pointer went down on.
struct Held {
    spot: BarSpot,
    by: Pointer,
    /// Along the bar, from the start of the thumb.
    grab: f32,
    /// When to do again what a press on that part does.
    again: Duration,
}

#[derive(Default)]
pub(crate) struct Bars {
    /// The scrollers the pointer is in.
    within: Vec<usize>,
    over: Option<BarSpot>,
    held: Option<Held>,
}

impl Bars {
    /// The part of the bar of `node` along `direction` that the pointer holds or is on.
    fn part_of(&self, node: usize, direction: Direction) -> Option<BarPart> {
        let held = self.held.as_ref().map(|held| held.spot);
        held.or(self.over)
            .filter(|spot| (spot.node, spot.direction) == (node, direction))
            .map(|spot| spot.part)
    }
}

/// Where a bar is, along it unless it says otherwise.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bar {
    pub(crate) direction: Direction,
    /// All that it takes, buttons included.
    strip: Rect,
    /// Where the thumb goes, and how far.
    track: (f32, f32),
    thumb: (f32, f32),
    has_buttons: bool,
    range: f32,
    offset: f32,
    shows_buttons: bool,
    /// The pointer holds the thumb or is on it.
    pub(crate) on_thumb: bool,
}

impl Bar {
    fn along(&self, point: Point) -> f32 {
        match self.direction {
            Direction::Column => point.y,
            Direction::Row => point.x,
        }
    }

    /// `length` of it from `at`, `thickness` across in the middle.
    fn piece(&self, at: f32, length: f32, thickness: f32) -> Rect {
        let off = (GUTTER - thickness) / 2.0;
        match self.direction {
            Direction::Column => Rect::new(self.strip.x + off, at, thickness, length),
            Direction::Row => Rect::new(at, self.strip.y + off, length, thickness),
        }
    }

    pub(crate) fn thumb(&self) -> Rect {
        self.piece(self.thumb.0, self.thumb.1, THICKNESS)
    }

    /// The buttons back and forward while they show.
    pub(crate) fn buttons(&self) -> Option<[Rect; 2]> {
        let (at, length) = self.track;
        self.shows_buttons.then(|| {
            [at - BUTTON_GAP - BUTTON, at + length + BUTTON_GAP]
                .map(|start| self.piece(start, BUTTON, BUTTON))
        })
    }

    fn part_at(&self, point: Point) -> BarPart {
        let at = self.along(point);
        let (track, thumb) = (self.track, self.thumb);
        if self.has_buttons && at < track.0 {
            BarPart::ButtonBack
        } else if self.has_buttons && at >= track.0 + track.1 {
            BarPart::ButtonForward
        } else if at < thumb.0 {
            BarPart::TrackBack
        } else if at >= thumb.0 + thumb.1 {
            BarPart::TrackForward
        } else {
            BarPart::Thumb
        }
    }
}

/// How far a bar has to end before the edge of its surface to show whole in a corner of
/// `radius`, when it is `side` from the edge along it.
fn clear_of_corner(radius: f32, side: f32) -> f32 {
    let across = radius - side - GUTTER / 2.0;
    let within = radius - THICKNESS / 2.0 - CORNER_GAP;
    if across <= 0.0 || within <= 0.0 {
        return 0.0;
    }
    let along = (within * within - across * across).max(0.0).sqrt();
    radius - along - THICKNESS / 2.0
}

/// Whether content `length` long does not fit `room`, rounding aside.
pub(crate) fn runs_past(length: f32, room: f32) -> bool {
    length > room + 0.5
}

impl Tree {
    fn scrollbars_of(&self, index: usize) -> Scrollbars {
        let own = self.node(index).layout.scrollbars;
        own.unwrap_or(self.metrics.scrollbars)
    }

    /// The room to leave beside the content of scroller `index` when it runs past its box
    /// `across` or `down`.
    pub(crate) fn bar_room(&self, index: usize, across: bool, down: bool) -> Insets {
        let on = |on: bool| if on { GUTTER } else { 0.0 };
        if self.scrollbars_of(index) != Scrollbars::Always {
            return Insets::ZERO;
        }
        Insets {
            right: on(down),
            bottom: on(across),
            ..Insets::ZERO
        }
    }

    /// The room for the bars of scroller `index` where its content is as large as `content`, with
    /// the padding.
    pub(crate) fn bars_needed(&self, index: usize, content: Size) -> Insets {
        let view = self.node(index).frame;
        self.bar_room(
            index,
            runs_past(content.width, view.width),
            runs_past(content.height, view.height),
        )
    }

    /// Makes the room for the bars of scroller `index` part of its padding, where `content`, with
    /// the padding, runs past its box. Returns whether that left the content less room.
    pub(crate) fn make_bar_room(&mut self, index: usize, content: Size) -> bool {
        let room = self.bars_needed(index, content);
        let room = self.node(index).scroll.bar_room.zip(room, f32::max);
        self.set_bar_room(index, room)
    }

    /// Has `room` be what of the padding of scroller `index` is for its bars. Returns whether
    /// that is another than before.
    pub(crate) fn set_bar_room(&mut self, index: usize, room: Insets) -> bool {
        let node = self.node_mut(index);
        let had = std::mem::replace(&mut node.scroll.bar_room, room);
        let more = room.zip(had, |room, had| room - had);
        node.padding = node.padding.zip(more, |padding, more| padding + more);
        room != had
    }

    /// The box of what scroller `index` is in that has round corners by the system, and those.
    fn surface_of(&self, index: usize) -> Option<(Rect, Corners)> {
        let root = self.root_of(index);
        let corners = self.metrics.corners;
        if !self.is_popover(root) {
            let size = self.metrics.size;
            return Some((Rect::new(0.0, 0.0, size.width, size.height), corners));
        }
        self.is_dialog(root)
            .then(|| (self.node(root).frame, Corners::all(corners.bottom_right)))
    }

    /// What the bar of scroller `index` along `direction` goes along the edge of.
    fn bar_view(&self, index: usize, direction: Direction) -> Rect {
        let below = self
            .below_header(index)
            .filter(|_| direction == Direction::Column);
        below.unwrap_or(self.node(index).frame)
    }

    /// How far a bar of scroller `index` stays from the start and the end of its view.
    fn bar_ends(&self, index: usize, direction: Direction) -> [f32; 2] {
        let Some((surface, corners)) = self.surface_of(index) else {
            return [MARGIN; 2];
        };
        if self.transformer_of(index).is_some() {
            return [MARGIN; 2];
        }
        let view = self.bar_view(index, direction);
        let left = view.x - surface.x;
        let top = view.y - surface.y;
        let right = surface.width - left - view.width;
        let bottom = surface.height - top - view.height;
        let clear = |radius: f32, side: f32, end: f32| {
            (clear_of_corner(radius, side.max(0.0)) - end.max(0.0)).max(MARGIN)
        };
        match direction {
            Direction::Column => [
                clear(corners.top_right, right, top),
                clear(corners.bottom_right, right, bottom),
            ],
            Direction::Row => [
                clear(corners.bottom_left, bottom, left),
                clear(corners.bottom_right, bottom, right),
            ],
        }
    }

    /// The bar of scroller `index` along `direction`, whether or not it shows now; `None` where
    /// there is nothing to scroll that way.
    fn bar(&self, index: usize, direction: Direction) -> Option<Bar> {
        let node = self.node(index);
        let (view, content, offset) = (node.frame, node.scroll.content, node.scroll.offset);
        let more_down = runs_past(content.height, view.height);
        let more_across = runs_past(content.width, view.width);
        let above = self.bar_view(index, direction).y - view.y;
        let view = self.bar_view(index, direction);
        let content = Size {
            height: content.height - above,
            ..content
        };
        let (start, room, content, offset, more, both) = match direction {
            Direction::Column => (
                view.y,
                view.height,
                content.height,
                offset.y,
                more_down,
                more_across,
            ),
            Direction::Row => (
                view.x,
                view.width,
                content.width,
                offset.x,
                more_across,
                more_down,
            ),
        };
        if !more {
            return None;
        }
        let [from, mut to] = self.bar_ends(index, direction);
        if both {
            to = to.max(GUTTER);
        }
        let has_buttons = self.metrics.scroll_buttons.is_some()
            && room - from - to >= 2.0 * (BUTTON + BUTTON_GAP + SHORTEST);
        let button = if has_buttons {
            BUTTON + BUTTON_GAP
        } else {
            0.0
        };
        let track = (room - from - to - 2.0 * button).max(0.0);
        let length = (track * room / content).max(SHORTEST).min(track);
        let range = content - room;
        let track = (start + from + button, track);
        let thumb = track.0 + (offset / range).clamp(0.0, 1.0) * (track.1 - length);
        let strip = match direction {
            Direction::Column => {
                Rect::new(view.x + view.width - GUTTER, view.y, GUTTER, view.height)
            }
            Direction::Row => Rect::new(view.x, view.y + view.height - GUTTER, view.width, GUTTER),
        };
        let part = self.bars.part_of(index, direction);
        let always = self.scrollbars_of(index) == Scrollbars::Always;
        Some(Bar {
            direction,
            strip,
            track,
            thumb: (thumb, length),
            has_buttons,
            range,
            offset,
            shows_buttons: has_buttons && (always || part.is_some()),
            on_thumb: part == Some(BarPart::Thumb),
        })
    }

    /// How much of the bars of scroller `index` shows, from 0 to 1.
    fn bars_shown(&self, index: usize) -> f32 {
        match self.scrollbars_of(index) {
            Scrollbars::Always => 1.0,
            Scrollbars::Hidden => 0.0,
            Scrollbars::Hover | Scrollbars::Scrolling => {
                let Some(moved) = self.node(index).scroll.moved else {
                    return 0.0;
                };
                let fading = self.now.saturating_sub(moved).saturating_sub(SHOWN);
                (1.0 - fading.as_secs_f32() / FADE.as_secs_f32()).max(0.0)
            }
        }
    }

    /// The bars of node `index` with how much of them shows; `None` where nothing does.
    pub(crate) fn scrollbars(&self, index: usize) -> Option<(f32, [Option<Bar>; 2])> {
        let shown = self.bars_shown(index);
        let bars = [Direction::Column, Direction::Row].map(|direction| self.bar(index, direction));
        (shown > 0.0).then_some((shown, bars))
    }

    /// The bar that shows at `point`, where the nodes are `path`.
    pub(crate) fn bar_at(&self, path: &[usize], point: Point) -> Option<BarSpot> {
        path.iter().rev().find_map(|&node| {
            if !self.node(node).scrolls() {
                return None;
            }
            let (_, bars) = self.scrollbars(node)?;
            let point = self.point_at(node, point);
            let bar = bars
                .into_iter()
                .flatten()
                .find(|bar| bar.strip.contains(point))?;
            Some(BarSpot {
                node,
                direction: bar.direction,
                part: bar.part_at(point),
            })
        })
    }

    /// Tells bars that the pointer is at `at`, where the nodes are `path`; it reaches them if
    /// `free`. Returns how many of `path` it reaches past a bar.
    pub(crate) fn point_at_bars(&mut self, at: Option<Point>, path: &[usize], free: bool) -> usize {
        let scrollers = path.iter().copied().filter(|&i| self.node(i).scrolls());
        let within = scrollers.collect();
        let over = at
            .filter(|_| free && self.bars.held.is_none())
            .and_then(|at| self.bar_at(path, at));
        self.paint_dirty |= over != self.bars.over;
        self.bars.within = within;
        self.bars.over = over;
        if self.bars.held.is_some() {
            return 0;
        }
        let scroller = over.and_then(|spot| path.iter().position(|&i| i == spot.node));
        scroller.map_or(path.len(), |at| at + 1)
    }

    /// Whether the pointer is on a bar or holds one.
    pub(crate) fn is_on_bar(&self) -> bool {
        self.bars.over.is_some() || self.bars.held.is_some()
    }

    pub(crate) fn holds_bar(&self) -> bool {
        self.bars.held.is_some()
    }

    /// Presses the bar that the pointer is on. Returns false when it is on none.
    pub(crate) fn press_bar(&mut self, by: Pointer) -> bool {
        let Some(spot) = self.bars.over.filter(|spot| self.is_live(spot.node)) else {
            return false;
        };
        let Some(bar) = self.bar(spot.node, spot.direction) else {
            return false;
        };
        self.bars.held = Some(Held {
            spot,
            by,
            grab: bar.along(self.point_at(spot.node, by.position)) - bar.thumb.0,
            again: self.now + REPEAT_AFTER,
        });
        self.step_bar();
        true
    }

    /// Moves what `pointer` holds. Returns whether it holds a bar.
    pub(crate) fn drag_bar(&mut self, pointer: Pointer) -> bool {
        let Some(held) = self.bars.held.as_mut().filter(|h| h.by.is(&pointer)) else {
            return false;
        };
        held.by = pointer;
        let (spot, grab) = (held.spot, held.grab);
        if spot.part == BarPart::Thumb
            && self.is_live(spot.node)
            && let Some(bar) = self.bar(spot.node, spot.direction)
        {
            let free = (bar.track.1 - bar.thumb.1).max(f32::EPSILON);
            let at = bar.along(self.point_at(spot.node, pointer.position));
            let at = (at - grab - bar.track.0) / free;
            self.scroll_along(spot, at.clamp(0.0, 1.0) * bar.range - bar.offset);
        }
        true
    }

    /// Lets go of the bar that `pointer` holds. Returns whether it held one.
    pub(crate) fn release_bar(&mut self, pointer: &Pointer) -> bool {
        let held = self.bars.held.take_if(|held| held.by.is(pointer));
        self.paint_dirty |= held.is_some();
        held.is_some()
    }

    fn scroll_along(&mut self, spot: BarSpot, by: f32) {
        let delta = match spot.direction {
            Direction::Column => Point { x: 0.0, y: -by },
            Direction::Row => Point { x: -by, y: 0.0 },
        };
        self.scroll_node(spot.node, delta);
    }

    /// Scrolls once for the button or the part of the track held, if the pointer is on it.
    fn step_bar(&mut self) {
        let Some(held) = &self.bars.held else {
            return;
        };
        let spot = held.spot;
        let at = self.point_at(spot.node, held.by.position);
        let Some(bar) = self.bar(spot.node, spot.direction) else {
            return;
        };
        if !bar.strip.contains(at) || bar.part_at(at) != spot.part {
            return;
        }
        let view = self.node(spot.node);
        let view = view.frame.inset(view.padding);
        let page = match spot.direction {
            Direction::Column => view.height,
            Direction::Row => view.width,
        };
        let step = self.metrics.scroll_buttons.map_or(0.0, |b| b.step);
        let by = match spot.part {
            BarPart::ButtonBack => -step,
            BarPart::TrackBack => -page,
            BarPart::Thumb => return,
            BarPart::TrackForward => page,
            BarPart::ButtonForward => step,
        };
        self.scroll_along(spot, by);
    }

    pub(crate) fn bar_time(&mut self) {
        let Some(held) = &mut self.bars.held else {
            return;
        };
        let (node, due) = (held.spot.node, self.now >= held.again);
        if due {
            held.again = self.now + REPEAT_EVERY;
        }
        if !self.is_live(node) {
            self.bars.held = None;
        } else if due {
            self.step_bar();
        }
    }

    /// Keeps the bars that are to show, and has those drawn that look different from the last time.
    pub(crate) fn fade_scrollbars(&mut self) {
        for index in 0..self.nodes.len() {
            let Some(node) = &self.nodes[index] else {
                continue;
            };
            let is_on = [Direction::Column, Direction::Row]
                .into_iter()
                .any(|direction| self.bars.part_of(index, direction).is_some());
            let within = self.bars.within.contains(&index);
            if !node.scrolls() || (node.scroll.moved.is_none() && !is_on && !within) {
                continue;
            }
            let mode = self.scrollbars_of(index);
            let now = self.now;
            let since = |at: Duration| now.saturating_sub(at);
            let moved = node.scroll.moved;
            let mut changed = false;
            let next = match mode {
                Scrollbars::Always | Scrollbars::Hidden => None,
                _ if is_on || (within && mode == Scrollbars::Hover) => {
                    changed |= moved.is_none_or(|at| since(at) > SHOWN);
                    Some(now)
                }
                _ => {
                    changed |= moved.is_some_and(|at| since(at) > SHOWN);
                    moved.filter(|&at| since(at) < SHOWN + FADE)
                }
            };
            self.node_mut(index).scroll.moved = next;
            if changed {
                self.redraw(index, Redraw::CHANGED);
            }
        }
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use lorius_gfx::{Color, Corners, Point};

    use super::{THICKNESS, clear_of_corner};
    use crate::automation::{TestApp, open};
    use crate::platform::{Pointer, PointerButton, ScrollButtons, WindowEvent};
    use crate::*;

    type View = dyn Fn(&State<u32>) -> Element;

    struct Page(Rc<View>);

    impl Component for Page {
        type State = State<u32>;

        fn init(&self, _: &mut InitCx) -> State<u32> {
            state(0)
        }

        fn view(&self, clicks: &State<u32>, cx: &mut ViewCx) -> Element {
            cx.read(clicks);
            (self.0)(clicks)
        }
    }

    fn show(scrollbars: Scrollbars, view: impl Fn(&State<u32>) -> Element + 'static) -> TestApp {
        let mut app = open(Page(Rc::new(view)), 200.0, 200.0);
        app.set_scrollbars(scrollbars);
        app
    }

    /// 1000 points of content in a view of 200, which a bar moves by 800 along 155.2.
    fn tall(clicks: &State<u32>) -> Rc<Scroll> {
        let clicks = clicks.clone();
        let content = row([])
            .label("content")
            .height(1000.0)
            .on_click(move |_, _| clicks.update(|clicks| *clicks += 1));
        scroll(Direction::Column, content)
    }

    fn offset(app: &mut TestApp) -> f32 {
        -app.find("'content'").frame().y
    }

    fn mouse(x: f32, y: f32) -> Pointer {
        Pointer::mouse(Point { x, y })
    }

    fn button(x: f32, y: f32) -> PointerButton {
        PointerButton {
            pointer: mouse(x, y),
            button: Button::Primary,
            modifiers: Modifiers::default(),
            count: 1,
        }
    }

    fn enter(app: &mut TestApp, x: f32, y: f32) {
        app.send(WindowEvent::PointerMoved(mouse(x, y)));
        app.advance(Duration::from_millis(50));
    }

    #[test]
    fn the_thumb_follows_the_pointer_wherever_that_goes() {
        let mut app = show(Scrollbars::Always, |clicks| tall(clicks));
        app.send(WindowEvent::PointerDown(button(194.0, 10.0)));
        app.send(WindowEvent::PointerMoved(mouse(194.0, 87.6)));
        assert!((offset(&mut app) - 400.0).abs() < 0.5);
        app.send(WindowEvent::PointerMoved(mouse(-50.0, 900.0)));
        assert_eq!(offset(&mut app), 800.0);
        app.send(WindowEvent::PointerUp(button(-50.0, 900.0)));
        app.send(WindowEvent::PointerMoved(mouse(194.0, 10.0)));
        assert_eq!(offset(&mut app), 800.0);
    }

    #[test]
    fn a_bar_starts_below_a_header() {
        let mut app = show(Scrollbars::Always, |clicks| {
            let clicks = clicks.clone();
            let pressed = row([])
                .label("header")
                .height(100.0)
                .on_click(move |_, _| clicks.update(|clicks| *clicks += 1));
            collection(0..50, ListLayout::rows(20.0), |i, _| {
                row([]).label(&format!("row {i}"))
            })
            .header(pressed)
        });
        let start = |app: &mut TestApp| app.find("'row 40'").frame().y;
        // Above, there is nothing of the bar to press.
        app.send(WindowEvent::PointerDown(button(194.0, 50.0)));
        app.send(WindowEvent::PointerUp(button(194.0, 50.0)));
        assert_eq!(app.count("'row 40'"), 0);
        // 1000 points of rows in a view of 100, moved by 900 along 70.
        app.send(WindowEvent::PointerDown(button(194.0, 110.0)));
        app.send(WindowEvent::PointerMoved(mouse(194.0, 180.0)));
        assert_eq!(start(&mut app), 0.0);
        app.send(WindowEvent::PointerUp(button(194.0, 180.0)));
        // A press on the track goes on by what shows below the header.
        app.send(WindowEvent::PointerDown(button(194.0, 105.0)));
        assert_eq!(start(&mut app), 100.0);
    }

    #[test]
    fn the_track_scrolls_by_what_shows_until_the_thumb_is_there() {
        let mut app = show(Scrollbars::Always, |clicks| tall(clicks));
        app.send(WindowEvent::PointerDown(button(194.0, 150.0)));
        assert_eq!(offset(&mut app), 200.0);
        app.advance(Duration::from_millis(300));
        assert_eq!(offset(&mut app), 200.0);
        app.advance(Duration::from_secs(2));
        assert_eq!(offset(&mut app), 600.0);
        app.send(WindowEvent::PointerUp(button(194.0, 150.0)));
        app.send(WindowEvent::PointerDown(button(194.0, 10.0)));
        assert_eq!(offset(&mut app), 400.0);
    }

    #[test]
    fn buttons_scroll_as_long_as_they_are_held() {
        let mut app = show(Scrollbars::Always, |clicks| tall(clicks));
        let icon = Icon::new("None", 'a');
        app.change(|metrics| {
            metrics.scroll_buttons = Some(ScrollButtons {
                step: 50.0,
                down: [icon; 2],
                across: [icon; 2],
            });
        });
        app.send(WindowEvent::PointerDown(button(194.0, 190.0)));
        assert_eq!(offset(&mut app), 50.0);
        app.advance(Duration::from_millis(1000));
        let held = offset(&mut app);
        assert!(held > 300.0, "{held}");
        app.send(WindowEvent::PointerUp(button(194.0, 190.0)));
        app.advance(Duration::from_millis(1000));
        assert_eq!(offset(&mut app), held);
        app.send(WindowEvent::PointerDown(button(194.0, 8.0)));
        assert_eq!(offset(&mut app), held - 50.0);
    }

    #[test]
    fn bars_that_always_show_have_room_of_their_own() {
        let mut app = show(Scrollbars::Always, |clicks| tall(clicks));
        assert_eq!(app.find("'content'").frame().width, 188.0);
        app.send(WindowEvent::Scroll {
            position: Point { x: 50.0, y: 50.0 },
            delta: Point { x: 0.0, y: -30.0 },
            precise: false,
            momentum: false,
        });
        assert_eq!(app.find("'content'").frame().width, 188.0);
        app.set_scrollbars(Scrollbars::Hover);
        assert_eq!(app.find("'content'").frame().width, 200.0);
        app.set_scrollbars(Scrollbars::Always);
        app.resize(200.0, 1000.0);
        assert_eq!(app.find("'content'").frame().width, 200.0);

        let mut app = show(Scrollbars::Always, |_| {
            let items = keyed((0..100u32).collect::<Vec<_>>(), |i| *i);
            collection(items, ListLayout::rows(20.0), |i, _| {
                row([]).label(&format!("row {i}"))
            })
        });
        assert_eq!(app.find("'row 0'").frame().width, 188.0);
    }

    #[test]
    fn a_scroller_as_wide_as_its_content_is_wider_by_the_bar() {
        let mut app = show(Scrollbars::Always, |_| {
            let content = row([]).label("content").size(50.0, 400.0);
            let list = scroll(Direction::Column, content).label("list");
            row([list]).align(Align::Start)
        });
        assert_eq!(app.find("'list'").frame().width, 62.0);
        assert_eq!(app.find("'content'").frame().width, 50.0);
    }

    #[test]
    fn an_element_decides_over_the_system() {
        let mut app = show(Scrollbars::Always, |clicks| {
            tall(clicks).scrollbars(Scrollbars::Hidden)
        });
        assert_eq!(app.find("'content'").frame().width, 200.0);
        app.send(WindowEvent::PointerDown(button(194.0, 150.0)));
        app.send(WindowEvent::PointerUp(button(194.0, 150.0)));
        assert_eq!(offset(&mut app), 0.0);
    }

    #[test]
    fn what_is_under_a_bar_gets_clicks_only_while_that_does_not_show() {
        let clicked = |scrollbars, x: f32| {
            let mut app = show(scrollbars, |clicks| {
                let count = text(clicks.get().to_string()).role("count");
                column([count.height(20.0), tall(clicks).height(180.0)])
            });
            enter(&mut app, x, 150.0);
            app.send(WindowEvent::PointerDown(button(194.0, 150.0)));
            app.send(WindowEvent::PointerUp(button(194.0, 150.0)));
            app.find("count").name() == "1"
        };
        assert!(clicked(Scrollbars::Scrolling, 100.0));
        assert!(!clicked(Scrollbars::Hover, 100.0));
        assert!(!clicked(Scrollbars::Always, 100.0));
    }

    #[test]
    fn bars_shown_by_the_pointer_go_after_it_left() {
        let mut app = show(Scrollbars::Hover, |clicks| {
            tall(clicks).scrollbar(Color::rgb(0xff0000))
        });
        let shows = |app: &mut TestApp| {
            let [[blue, _, red, _]] = app.colors([(194.0, 20.0)]);
            red > blue
        };
        assert!(!shows(&mut app));
        enter(&mut app, 100.0, 100.0);
        app.advance(Duration::from_secs(3));
        assert!(shows(&mut app));
        app.send(WindowEvent::PointerLeft);
        app.advance(Duration::from_secs(3));
        assert!(!shows(&mut app));
    }

    #[test]
    fn the_thumb_is_darker_while_the_pointer_is_on_it_or_holds_it() {
        let mut app = show(Scrollbars::Always, |clicks| tall(clicks));
        let shade = |app: &mut TestApp| {
            let [thumb, beside, track] = app.colors([(194.0, 20.0), (190.0, 20.0), (194.0, 100.0)]);
            assert_eq!((beside[0], track[0]), (255, 255));
            thumb[0]
        };
        enter(&mut app, 194.0, 100.0);
        let rest = shade(&mut app);
        enter(&mut app, 194.0, 20.0);
        let over = shade(&mut app);
        assert!(over < rest, "{over} {rest}");
        app.send(WindowEvent::PointerDown(button(194.0, 20.0)));
        enter(&mut app, 50.0, 20.0);
        assert_eq!(shade(&mut app), over);
        app.send(WindowEvent::PointerUp(button(50.0, 20.0)));
        assert_eq!(shade(&mut app), rest);
    }

    #[test]
    fn a_finger_on_a_bar_moves_the_content() {
        let mut app = show(Scrollbars::Always, |clicks| tall(clicks));
        app.find("'content'").swipe_off((100.0, 0.0), (0.0, -60.0));
        let moved = offset(&mut app);
        assert!((30.0..=60.0).contains(&moved), "{moved}");
    }

    #[test]
    fn the_focus_stays_as_a_bar_is_pressed() {
        let mut app = show(Scrollbars::Always, |clicks| {
            let field = text_input("").label("field").height(20.0);
            column([field, tall(clicks).height(180.0)])
        });
        app.find("'field'").click();
        app.send(WindowEvent::PointerDown(button(194.0, 180.0)));
        app.send(WindowEvent::PointerUp(button(194.0, 180.0)));
        assert!(app.find("'field'").is("focused"));
    }

    #[test]
    fn the_end_of_a_bar_fits_a_round_corner() {
        let radius = 16.0;
        let end = clear_of_corner(radius, 0.0);
        // From the middle of the round end of the thumb to that of the corner.
        let (x, y) = (radius - 6.0, radius - end - THICKNESS / 2.0);
        assert!(x.hypot(y) + THICKNESS / 2.0 < radius);
        assert_eq!(clear_of_corner(radius, 20.0), 0.0);
        assert_eq!(clear_of_corner(0.0, 0.0), 0.0);
    }

    #[test]
    fn only_a_bar_in_a_corner_of_the_window_ends_before_it() {
        let ends = |right: f32| {
            let mut app = show(Scrollbars::Always, move |clicks| {
                let view = tall(clicks).scrollbar(Color::rgb(0xff0000));
                row([view.grow(1.0), row([]).width(right)])
            });
            app.change(|metrics| metrics.corners = Corners::all(16.0));
            app.send(WindowEvent::Scroll {
                position: Point { x: 50.0, y: 50.0 },
                delta: Point { x: 0.0, y: -800.0 },
                precise: false,
                momentum: false,
            });
            let x = 194.0 - right;
            app.colors([(x, 194.0), (x, 188.0)])
                .map(|[blue, _, red, _]| red > blue)
        };
        assert_eq!(ends(0.0), [false, true]);
        assert_eq!(ends(20.0), [true, true]);
    }
}
