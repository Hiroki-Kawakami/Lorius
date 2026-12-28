/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Moves what the tree shows from how it was to how it is. Layout, the pointer and the focus are
//! at the end of it all along.

use lorius_gfx::{Color, Point, Size};

use crate::core::animation::{Entrance, Motion, Presence, Run, same_colors};
use crate::core::geometry::RectExt;
use crate::core::popover::{Form, PopoverNode};
use crate::core::redraw::Redraw;
use crate::core::style::{Condition, Visual};
use crate::core::tree::{Node, NodeKind, Tree};
use crate::platform::PanelPose;
use crate::render::foreground_from;

/// A node no view places any more, whose picture stays in the one it was in.
pub(crate) struct Leaving {
    pub(crate) node: usize,
    /// Tells it from others when it comes back.
    key: Option<u64>,
    /// Where the content of the node it was in started, which it moves along with.
    from: Point,
}

/// What a node is in.
#[derive(Clone, Copy)]
struct Around {
    /// Where its content starts, in the window.
    origin: Point,
    /// Without its padding.
    room: Size,
    /// The conditions of the nearest state source.
    source: Condition,
}

impl Node {
    /// Where what is in it starts, in the window, or would if nothing had come or gone before
    /// what stayed in view.
    pub(crate) fn content_origin(&self) -> Point {
        if self.transform().is_some() {
            // The middle is what stays in place in there.
            return self.frame.inset(self.padding).center();
        }
        let scroll = &self.scroll;
        let across = match &self.kind {
            NodeKind::Collection(collection) => collection.across(scroll.offset.x),
            _ => scroll.offset.x,
        };
        Point {
            x: self.frame.x - across + scroll.shift.x,
            y: self.frame.y - scroll.offset.y + scroll.shift.y,
        }
    }
}

fn is_near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

impl Tree {
    /// Whether there may be anything for [`animate`](Self::animate) to do.
    pub(crate) fn is_animated(&self) -> bool {
        self.paint_dirty || self.touched || self.moving || self.cycling || self.settling
    }

    /// Starts what the last view, layout and conditions have move, and ends what is over.
    pub(crate) fn animate(&mut self) {
        // What it shows as it ends has yet to be painted.
        self.touched |= self.moving || self.cycling;
        self.moving = false;
        self.cycling = false;
        for root in self.root.into_iter().chain(self.popovers()) {
            let around = Around {
                origin: Point::default(),
                room: self.metrics.size,
                source: Condition::NONE,
            };
            self.animate_in(root, around);
        }
        for popover in std::mem::take(&mut self.leaving) {
            if self.goes_on_leaving(popover) {
                self.redraw_moving(popover);
                self.leaving.push(popover);
            } else {
                self.discard(popover);
            }
        }
        self.settling = false;
        self.unshown = false;
        self.touched |= self.moving || self.cycling;
    }

    fn animate_in(&mut self, index: usize, around: Around) {
        let node = self.node(index);
        if let NodeKind::Empty = node.kind {
            return;
        }
        let source = self.source_of(index, around.source);
        let node = self.node(index);
        let condition = node.look_condition(source);
        // What is transformed has nowhere to go in there.
        let transformed = node.transform().and(node.children.first());
        let transformed = transformed.map(|&content| self.node(content).frame);
        let inside = Around {
            origin: match (&node.kind, transformed) {
                (NodeKind::Component(_), _) => around.origin,
                (_, Some(frame)) => Point {
                    x: frame.x,
                    y: frame.y,
                },
                _ => node.content_origin(),
            },
            room: match (&node.kind, transformed) {
                (NodeKind::Component(_), _) => around.room,
                (_, Some(frame)) => frame.size(),
                _ => node.frame.inset(node.padding).size(),
            },
            source: if node.on.state_source {
                condition
            } else {
                source
            },
        };
        if let NodeKind::Popover(_) = node.kind {
            // Its content is as large as it, so its window comes and goes with that.
            if let Some(&content) = node.children.first() {
                let content = self.element_of(content);
                self.enter(index, self.node(content).look.appear());
                self.node_mut(content).new_from = None;
            }
        } else {
            self.enter(index, node.look.appear());
        }
        let node = self.node(index);
        if node.look.moves() || node.moving.is_some() {
            self.follow_look(index, condition, around);
        }
        let mut at = 0;
        while let Some(&child) = self.node(index).children.get(at) {
            if !self.is_popover(child) && !self.node(child).left_out {
                let mut inside = inside;
                if self.header_of(index) == Some(child) {
                    inside.origin.y = self.node(index).frame.y;
                }
                self.animate_in(child, inside);
            }
            at += 1;
        }
        for leaving in std::mem::take(&mut self.node_mut(index).leaving) {
            if self.goes_on_leaving(leaving.node) {
                self.redraw_moving(leaving.node);
                self.node_mut(index).leaving.push(leaving);
            } else {
                self.redraw(index, Redraw::CHANGED);
                self.discard(leaving.node);
            }
        }
    }

    /// The conditions node `index` can inherit, where those of the nearest state source around it
    /// are `source`.
    pub(crate) fn source_of(&self, index: usize, source: Condition) -> Condition {
        let marked = self
            .node(index)
            .marks
            .filter(|&marked| self.is_live(marked));
        marked.map_or(source, |marked| self.node(marked).look_condition(source))
    }

    /// Has node `index` come out of the pose of `appear` if it is new.
    fn enter(&mut self, index: usize, appear: Option<Entrance>) {
        let Some(from) = self.node_mut(index).new_from.take() else {
            return;
        };
        let Some(Entrance { motion, pose }) = appear.filter(|e| e.motion.moves()) else {
            return;
        };
        if self.unshown {
            return;
        }
        let run = Run {
            from,
            since: self.now,
            motion,
        };
        let moving = self.node_mut(index).moving.get_or_insert_default();
        moving.presence = Some(Presence { run, to: 1.0, pose });
    }

    /// Has node `index` go on from how it shows to how it is to.
    fn follow_look(&mut self, index: usize, condition: Condition, around: Around) {
        let now = self.now;
        let node = self.node(index);
        let visual = node.look.at(condition);
        let frame = node.frame;
        let at = Point {
            x: frame.x - around.origin.x,
            y: frame.y - around.origin.y,
        };
        let mut moving = node.moving.as_deref().cloned().unwrap_or_default();
        let look = &node.look;
        let before = moving.condition;
        let starts = moving.placed && !self.settling;

        if starts && !same_colors(&moving.visual, &visual) {
            let motion = look.motion(before, condition, |v| v.color_motion);
            let from = match &moving.color {
                Some(_) => {
                    let foreground = foreground_from(self, node.parent);
                    moving.visual(now, moving.visual.clone(), foreground)
                }
                None => moving.visual.clone(),
            };
            moving.color = motion.moves().then_some(Run {
                from,
                since: now,
                motion,
            });
        } else if self.settling {
            moving.color = None;
        }

        // It is somewhere else because what it marks moved, not for marking another.
        let along = node.marks.is_some() && node.marks == moving.marked;
        let motion = |of: fn(&Visual) -> Option<Motion>| {
            if along || !starts {
                Motion::NONE
            } else {
                look.motion(before, condition, of)
            }
        };
        if !(is_near(at.x, moving.at.x) && is_near(at.y, moving.at.y)) || !starts {
            let off = moving.off(now);
            let from = Point {
                x: off.x + moving.at.x - at.x,
                y: off.y + moving.at.y - at.y,
            };
            let motion = motion(|v| v.position_motion);
            moving.position = motion.moves().then_some(Run {
                from,
                since: now,
                motion,
            });
        }
        let size = frame.size();
        if !(is_near(size.width, moving.size.width) && is_near(size.height, moving.size.height))
            || !starts
        {
            let from = moving.size(now);
            let motion = motion(|v| v.size_motion);
            moving.resize = motion.moves().then_some(Run {
                from,
                since: now,
                motion,
            });
        }

        if visual.keyframes.is_none() {
            moving.cycle = None;
        } else if moving.cycle.is_none() || visual.keyframes != moving.visual.keyframes {
            moving.cycle = Some(now);
        }
        // Where it may go, which is not only where it is laid out.
        let place = node.parent.filter(|_| !self.is_popover(index));
        let cycles = moving.cycle.is_some() && !self.shown_part(place.unwrap_or(index)).is_empty();

        moving.placed = true;
        moving.marked = node.marks;
        moving.condition = condition;
        moving.visual = visual;
        moving.at = at;
        moving.size = size;
        moving.room = Size {
            width: around.room.width - size.width,
            height: around.room.height - size.height,
        };
        self.cycling |= cycles;
        let goes_on = moving.go_on(now);
        self.moving |= goes_on;
        let shows = cycles || goes_on;
        // How it shows as it ends is new too.
        let redraws = std::mem::replace(&mut moving.shows, shows) || shows;
        self.node_mut(index).moving = Some(Box::new(moving));
        if redraws {
            self.redraw(index, Redraw::MOVED);
        }
    }

    /// How node `index` is to go once no view places it, where its picture is to stay for that.
    fn exit_of(&self, index: usize) -> Option<Entrance> {
        let node = self.node(index);
        let element = match (&node.kind, node.children.first()) {
            (NodeKind::Popover(_), Some(&content)) => self.element_of(content),
            _ => self.element_of(index),
        };
        let element = self.node(element);
        let never_shown = self.unshown || node.new_from.is_some() || element.new_from.is_some();
        let exit = element.look.disappear().or(element.look.appear());
        exit.filter(|exit| !never_shown && !self.at_once && exit.motion.moves())
    }

    pub(crate) fn appears_slowly(&self, index: usize) -> bool {
        self.node(self.element_of(index)).look.appear().is_some()
    }

    pub(crate) fn leaves_slowly(&self, index: usize) -> bool {
        self.exit_of(index).is_some()
    }

    /// Takes away node `index`, whose picture stays until it has disappeared, if it is to do that.
    pub(crate) fn take_away(&mut self, index: usize) {
        let node = self.node(index);
        let parent = node.parent.filter(|&parent| self.is_live(parent));
        let from = parent.map(|parent| self.node(parent).content_origin());
        self.take_away_as(index, node.key, from.unwrap_or_default());
    }

    /// [`take_away`](Self::take_away) from a node that knows it by `key`, and whose content
    /// started at `from` when it was placed.
    pub(crate) fn take_away_as(&mut self, index: usize, key: Option<u64>, from: Point) {
        let is_popover = self.is_popover(index);
        let parent = self.node(index).parent.filter(|&p| self.is_live(p));
        let Some(exit) = self
            .exit_of(index)
            .filter(|_| is_popover || parent.is_some())
        else {
            self.remove(index);
            return;
        };
        let shown = if is_popover {
            index
        } else {
            self.element_of(index)
        };
        self.retire(index, shown, exit);
        match parent.filter(|_| !is_popover) {
            Some(parent) => self.node_mut(parent).leaving.push(Leaving {
                node: index,
                key,
                from,
            }),
            None => {
                self.node_mut(index).parent = None;
                self.leaving.push(index);
            }
        }
    }

    /// Has the picture of node `index` go into the pose of `exit`, which node `shown` in it shows.
    fn retire(&mut self, index: usize, shown: usize, exit: Entrance) {
        let now = self.now;
        let moving = self.node_mut(shown).moving.get_or_insert_default();
        let from = moving.presence.as_ref().map_or(1.0, |p| p.amount(now));
        moving.presence = Some(Presence {
            run: Run {
                from,
                since: now,
                motion: exit.motion,
            },
            to: 0.0,
            pose: exit.pose,
        });
        self.let_go(index);
        self.moving = true;
    }

    fn goes_on_leaving(&mut self, index: usize) -> bool {
        let shown = if self.is_popover(index) {
            index
        } else {
            self.element_of(index)
        };
        let presence = self.node(shown).moving.as_ref().and_then(|m| m.presence);
        let goes_on = presence.is_some_and(|presence| !presence.run.is_over(self.now));
        self.moving |= goes_on;
        goes_on
    }

    /// Has the new node `index` in `parent` go on from the picture of the one it comes back as,
    /// if that is still there.
    pub(crate) fn come_back(&mut self, parent: usize, index: usize, key: Option<u64>) {
        if self.node(index).new_from.is_none() {
            return;
        }
        let place = self.node(index).place;
        let is_same = |leaving: &Leaving| {
            let old = self.node(leaving.node);
            let same_place = key.is_some() || old.place == place;
            leaving.key == key && same_place && old.is_like(self.node(index))
        };
        let Some(at) = self.node(parent).leaving.iter().position(is_same) else {
            return;
        };
        let old = self.node_mut(parent).leaving.remove(at).node;
        let amount = self.amount_of(self.element_of(old));
        self.discard(old);
        let element = self.element_of(index);
        self.node_mut(element).new_from = Some(amount);
    }

    /// Ends what is left of the popover that node `opener` opened before. Returns how much of it
    /// there was.
    pub(crate) fn end_popover_of(&mut self, opener: usize) -> Option<f32> {
        let of_it = |&popover: &usize| self.node(popover).opened_by == Some(opener);
        let at = self.leaving.iter().position(of_it)?;
        let popover = self.leaving.remove(at);
        let amount = self.amount_of(popover);
        self.discard(popover);
        Some(amount)
    }

    fn amount_of(&self, index: usize) -> f32 {
        let presence = self.node(index).moving.as_ref().and_then(|m| m.presence);
        presence.map_or(1.0, |presence| presence.amount(self.now))
    }

    /// Lets go of the picture of node `index`, which was taken away already.
    pub(crate) fn discard(&mut self, index: usize) {
        let node = self.free_node(index);
        let leaving = node.leaving.into_iter().map(|leaving| leaving.node);
        for child in node.children.into_iter().chain(leaving) {
            self.discard(child);
        }
    }

    /// The pictures of nodes taken away from node `index`, with how far each is to be moved to go
    /// along with that.
    pub(crate) fn leaving_in(&self, index: usize) -> impl Iterator<Item = (usize, Point)> {
        let node = self.node(index);
        let to = node.content_origin();
        let goes_on = |leaving: &&Leaving| {
            let shown = self.node(self.element_of(leaving.node));
            let presence = shown.moving.as_ref().and_then(|moving| moving.presence);
            presence.is_some_and(|presence| !presence.run.is_over(self.now))
        };
        node.leaving.iter().filter(goes_on).map(move |leaving| {
            let by = Point {
                x: to.x - leaving.from.x,
                y: to.y - leaving.from.y,
            };
            (leaving.node, by)
        })
    }

    /// How the window of dialog `index` shows, or `None` for one that is no dialog.
    pub(crate) fn panel_pose(&self, index: usize) -> Option<PanelPose> {
        if !self.is_dialog(index) {
            return None;
        }
        let node = self.node(index);
        let Some(moving) = &node.moving else {
            return Some(PanelPose::REST);
        };
        let drawn = moving.drawn(self.now, Default::default(), Color::TRANSPARENT);
        Some(PanelPose {
            offset: drawn.offset,
            scale: drawn.scale,
            opacity: drawn.opacity,
        })
    }

    /// The color dialogs cover the window with. As one comes or goes, so does its color.
    pub(crate) fn scrim(&self) -> Option<Color> {
        let dialogs = self.popovers().into_iter().chain(self.leaving.clone());
        dialogs.fold(None, |under, popover| {
            let NodeKind::Popover(PopoverNode {
                form: Form::Dialog {
                    scrim: Some(scrim), ..
                },
                ..
            }) = &self.node(popover).kind
            else {
                return under;
            };
            let shown = self.panel_pose(popover).map_or(1.0, |pose| pose.opacity);
            if shown >= 1.0 {
                return Some(*scrim);
            }
            let mixed = under.unwrap_or(Color::TRANSPARENT).mix(*scrim, shown);
            (mixed.a > 0.0).then_some(mixed)
        })
    }

    /// Has nothing go on from how it shows to what the next view says.
    pub(crate) fn settle_looks(&mut self) {
        self.settling = true;
    }

    /// Whether item `index`, which a collection just built, was only out of view before.
    pub(crate) fn was_there(&mut self, index: usize) {
        let mut at = index;
        loop {
            self.node_mut(at).new_from = None;
            let node = self.node(at);
            match (&node.kind, node.children.first()) {
                (NodeKind::Component(_), Some(&child)) => at = child,
                _ => return,
            }
        }
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use lorius_gfx::{Color, Rect, Size};

    use crate::automation::{TestApp, open};
    use crate::platform::WindowId;
    use crate::*;

    const BLACK: Color = Color::rgb(0x000000);
    const WHITE: Color = Color::rgb(0xffffff);
    const RED: Color = Color::rgb(0xff0000);

    struct Shown<F> {
        value: State<i32>,
        view: F,
    }

    impl<F: Fn(i32, &mut ViewCx) -> Element + 'static> Component for Shown<F> {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
            let value = cx.read(&self.value);
            (self.view)(value, cx)
        }
    }

    struct Test {
        app: TestApp,
        value: State<i32>,
    }

    /// Shows `view` of 0 on black in a window of 100 by 100.
    fn show(view: impl Fn(i32, &mut ViewCx) -> Element + 'static) -> Test {
        let value = state(0);
        let view = move |value, cx: &mut ViewCx| -> Element {
            let inside = view(value, cx);
            column([inside]).background(BLACK).grow(1.0).into_element()
        };
        let shown = Shown {
            value: value.clone(),
            view,
        };
        let app = open(shown, 100.0, 100.0);
        Test { app, value }
    }

    impl Test {
        fn set(&mut self, value: i32) {
            self.value.set(value);
            self.app.advance(Duration::ZERO);
        }

        fn wait(&mut self, ms: u64) {
            self.app.advance(Duration::from_millis(ms));
        }

        /// How much green there is at a point: with black and white, how light it is.
        fn light(&mut self, x: f32, y: f32) -> u8 {
            self.app.colors([(x, y)])[0][1]
        }

        fn is_moving(&self) -> bool {
            self.app.motions().0
        }
    }

    /// 100 ms, without speeding up or slowing down.
    fn even() -> Motion {
        Motion::new(Duration::from_millis(100)).easing(Easing::Linear)
    }

    fn square(color: Color) -> Rc<Flex> {
        row([]).size(20.0, 20.0).background(color)
    }

    fn between(low: u8, value: u8, high: u8) {
        assert!(low < value && value < high, "{low} < {value} < {high}");
    }

    #[test]
    fn a_color_goes_on_from_how_it_shows() {
        let mut test = show(|value, _| {
            let color = if value == 1 { WHITE } else { BLACK };
            square(color)
                .animate(transition(Animated::COLOR, even()))
                .into_element()
        });
        test.set(1);
        assert_eq!(test.light(10.0, 10.0), 0);
        test.wait(50);
        let half = test.light(10.0, 10.0);
        between(20, half, 235);
        test.set(0);
        assert_eq!(test.light(10.0, 10.0), half, "it turns around where it is");
        test.wait(50);
        between(0, test.light(10.0, 10.0), half);
        test.wait(60);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (0, false));
    }

    #[test]
    fn a_condition_says_how_it_is_entered() {
        let mut test = show(|_, _| {
            let square = square(BLACK)
                .label("square")
                .animate(transition(Animated::COLOR, even()))
                .when(Condition::HOVERED, |v| {
                    v.background(WHITE)
                        .animate(transition(Animated::COLOR, Motion::NONE))
                });
            column([square, row([]).size(20.0, 20.0).label("other")]).into_element()
        });
        test.app.find("'square'").hover();
        assert_eq!(test.light(10.0, 10.0), 255);
        test.app.find("'other'").hover();
        assert_eq!(test.light(10.0, 10.0), 255);
        test.wait(50);
        between(20, test.light(10.0, 10.0), 235);
        test.wait(60);
        assert_eq!(test.light(10.0, 10.0), 0);
    }

    #[test]
    fn a_box_moves_and_grows_while_layout_is_done() {
        let mut test = show(|value, _| {
            let moves = Animated::POSITION | Animated::SIZE;
            let (space, width) = if value == 1 {
                (40.0, 40.0)
            } else {
                (0.0, 20.0)
            };
            let square = square(WHITE).width(width).label("square");
            row([
                row([]).width(space),
                square.animate(transition(moves, even())),
            ])
            .into_element()
        });
        test.set(1);
        test.wait(50);
        let frame = test.app.find("'square'").frame();
        assert_eq!(frame, Rect::new(40.0, 0.0, 40.0, 20.0));
        let lit = [18.0, 22.0, 48.0, 52.0].map(|x| test.light(x, 10.0));
        assert_eq!(lit, [0, 255, 255, 0]);
        test.wait(60);
        let lit = [38.0, 42.0, 78.0, 82.0].map(|x| test.light(x, 10.0));
        assert_eq!(lit, [0, 255, 255, 0]);
    }

    fn fading(value: i32, animate: impl Fn(Rc<Flex>) -> Rc<Flex>) -> Element {
        let mut all = row([]);
        if value % 2 == 1 {
            all = all.children([animate(square(WHITE).key("square").label("square"))]);
        }
        let after = square(RED).key("after").label("after");
        all.children([after]).into_element()
    }

    #[test]
    fn what_appears_goes_the_same_way_back() {
        let mut test = show(|value, _| {
            fading(value, |square| {
                square.animate(appear(even(), |f| f.opacity(0.0)))
            })
        });
        test.set(1);
        assert_eq!(test.light(10.0, 10.0), 0);
        test.wait(50);
        between(20, test.light(10.0, 10.0), 235);
        test.wait(60);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (255, false));

        test.set(2);
        assert_eq!(test.app.count("'square'"), 0);
        assert_eq!(test.app.find("'after'").frame().x, 0.0, "no room is left");
        test.wait(110);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (0, false));
    }

    #[test]
    fn what_disappears_stays_only_as_a_picture() {
        let mut test = show(|value, _| {
            let square = square(WHITE).on_press(|_| {}).label("square");
            let mut all = column([row([]).size(20.0, 40.0).label("under")]);
            if value == 0 {
                let absolute = square.absolute(Edges {
                    left: Some(0.0),
                    top: Some(0.0),
                    ..Edges::default()
                });
                all = all.children([absolute.animate(disappear(even(), |f| f.opacity(0.0)))]);
            }
            all.into_element()
        });
        test.app.key("tab");
        assert!(test.app.find("'square'").is("focused"));
        test.set(1);
        assert_eq!(test.app.count("focused"), 0);
        test.wait(50);
        between(20, test.light(10.0, 10.0), 235);
        test.app.find("'under'").click();
        test.set(0);
        assert_eq!(test.light(10.0, 10.0), 255, "without appear, it is there");
    }

    #[test]
    fn what_comes_back_goes_on_from_its_picture() {
        let mut test = show(|value, _| {
            fading(value, |square| {
                square
                    .animate(appear(even(), |f| f.opacity(0.0)))
                    .animate(disappear(even(), |f| f.opacity(0.0)))
            })
        });
        test.set(1);
        test.wait(200);
        test.set(2);
        test.wait(70);
        let left = test.app.colors([(10.0, 10.0)]);
        test.set(3);
        assert_eq!(test.app.colors([(30.0, 10.0)])[0][2], 255);
        assert_ne!(left, [[0, 0, 0, 255]]);
        let light = test.light(10.0, 10.0);
        between(20, light, 200);
        test.wait(40);
        between(light, test.light(10.0, 10.0), 255);
    }

    /// Made of another element, as the parts of a component library are.
    #[derive(Clone)]
    struct Part {
        common: Common,
        made_of: Element,
    }

    impl Widget for Part {
        fn common(&self) -> &Common {
            &self.common
        }

        fn common_mut(&mut self) -> &mut Common {
            &mut self.common
        }

        fn build(&self, _: &mut ViewCx) -> Built {
            Rc::clone(&self.made_of).into()
        }
    }

    #[test]
    fn what_another_size_brings_is_there_at_once() {
        let mut test = show(|value, _| {
            sized(SizedBy::SIZE, move |size: Size, _: &mut ViewCx| {
                let part = |key: &'static str| {
                    square(WHITE)
                        .animate(appear(even(), |f| f.opacity(0.0)))
                        .animate(disappear(even(), |f| f.opacity(0.0)))
                        .key(key)
                };
                let shown = if size.width < 90.0 {
                    vec![row([]).size(40.0, 20.0).key("space"), part("narrow")]
                } else if value == 0 {
                    vec![part("wide")]
                } else {
                    vec![part("wide"), part("more")]
                };
                row([]).children(shown)
            })
            .grow(1.0)
            .into_element()
        });
        test.wait(110);
        test.app.resize(80.0, 100.0);
        test.wait(0);
        assert_eq!((test.light(10.0, 10.0), test.light(50.0, 10.0)), (0, 255));
        test.app.resize(100.0, 100.0);
        test.wait(0);
        assert_eq!((test.light(10.0, 10.0), test.light(50.0, 10.0)), (255, 0));
        test.set(1);
        assert_eq!(test.light(30.0, 10.0), 0, "a view brings this");
        test.wait(50);
        between(20, test.light(30.0, 10.0), 235);
    }

    #[test]
    fn nothing_comes_back_as_another_type() {
        let mut test = show(|value, _| {
            let square = square(WHITE)
                .animate(appear(even(), |f| f.opacity(0.0)))
                .animate(disappear(even(), |f| f.opacity(0.0)));
            // Beside the picture of the one before.
            let part = Part {
                common: Common::default(),
                made_of: square.clone().absolute(Edges {
                    left: Some(60.0),
                    top: Some(0.0),
                    ..Edges::default()
                }),
            };
            let shown: Option<Element> = match value {
                0 => Some(square.key("square")),
                1 => None,
                _ => Some(Rc::new(part).key("square")),
            };
            row([]).children(shown).into_element()
        });
        test.set(1);
        test.wait(50);
        test.set(2);
        assert_eq!(test.light(70.0, 10.0), 0);
        between(20, test.light(10.0, 10.0), 235);
        test.wait(110);
        assert_eq!((test.light(70.0, 10.0), test.light(10.0, 10.0)), (255, 0));
    }

    #[test]
    fn another_type_does_not_go_on_from_the_one_before() {
        let mut test = show(|value, _| {
            let color = if value == 0 { BLACK } else { WHITE };
            let square = square(color).animate(transition(Animated::COLOR, even()));
            let part = Part {
                common: Common::default(),
                made_of: square.clone(),
            };
            if value == 2 {
                Rc::new(part).key("square").into_element()
            } else {
                square.key("square").into_element()
            }
        });
        test.set(2);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (255, false));
        test.set(0);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (0, false));
        test.set(1);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (0, true));
    }

    #[test]
    fn disappearing_can_be_at_once() {
        let mut test = show(|value, _| {
            fading(value, |square| {
                square
                    .animate(appear(even(), |f| f.opacity(0.0)))
                    .animate(disappear(Motion::NONE, |f| f))
            })
        });
        test.set(1);
        test.wait(200);
        test.set(2);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (0, false));
    }

    #[test]
    fn nothing_appears_with_the_window() {
        let mut test = show(|value, _| {
            fading(value + 1, |square| {
                square.animate(appear(even(), |f| f.opacity(0.0)))
            })
        });
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (255, false));
    }

    #[test]
    fn a_row_appears_when_it_is_new_but_not_when_it_scrolls_into_view() {
        let mut test = show(|value, _| {
            let rows: Vec<i32> = match value {
                0 => (0..20).collect(),
                _ => std::iter::once(100).chain(1..20).collect(),
            };
            let row = |n: &i32, _: &mut ViewCx| {
                row([])
                    .background(WHITE)
                    .label(&n.to_string())
                    .animate(appear(even(), |f| f.opacity(0.0)))
            };
            collection(keyed(rows, |n| *n), ListLayout::rows(20.0), row)
                .height(80.0)
                .into_element()
        });
        test.app.find("'2'").scroll(0.0, 60.0);
        assert_eq!((test.light(10.0, 70.0), test.is_moving()), (255, false));
        test.app.find("'5'").scroll(0.0, -60.0);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (255, false));
        test.set(1);
        assert_eq!((test.light(10.0, 30.0), test.is_moving()), (255, true));
        assert_eq!((test.app.count("'0'"), test.app.count("'100'")), (0, 1));
        test.wait(110);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (255, false));
    }

    #[test]
    fn rows_that_stay_in_view_do_not_move_as_others_come_before_them() {
        for layout in [ListLayout::rows(20.0), ListLayout::fitted_rows()] {
            let mut test = show(move |value, _| {
                let rows: Vec<i32> = match value {
                    0 => (0..20).collect(),
                    1 => (-3..20).collect(),
                    _ => (-3..20).filter(|n| *n != 4).collect(),
                };
                let row = |n: &i32, _: &mut ViewCx| {
                    let color = if n % 2 == 0 { WHITE } else { BLACK };
                    let moves = transition(Animated::POSITION, even());
                    square(color).label(&n.to_string()).animate(moves)
                };
                collection(keyed(rows, |n| *n), layout.clone(), row)
                    .height(80.0)
                    .into_element()
            });
            let lit = |test: &mut Test| [10.0, 30.0, 50.0, 70.0].map(|y| test.light(10.0, y));
            test.app.find("'2'").scroll(0.0, 60.0);
            assert_eq!(lit(&mut test), [0, 255, 0, 255]);
            test.set(1);
            assert_eq!(lit(&mut test), [0, 255, 0, 255]);
            assert!(!test.is_moving());
            test.set(2);
            assert_eq!(
                lit(&mut test),
                [0, 0, 0, 255],
                "it starts from where it was"
            );
            assert!(test.is_moving());
            test.wait(110);
            assert_eq!(lit(&mut test), [0, 0, 255, 0]);
        }
    }

    #[test]
    fn a_row_disappears_where_it_was() {
        let mut test = show(|value, _| {
            let rows: Vec<i32> = (0..20).filter(|n| value == 0 || *n != 4).collect();
            let item = |n: &i32, _: &mut ViewCx| {
                let shown = if *n == 4 { WHITE } else { Color::TRANSPARENT };
                square(shown)
                    .animate(disappear(even(), |f| f.opacity(0.0)))
                    .label(&n.to_string())
            };
            let list = collection(keyed(rows, |n| *n), ListLayout::rows(20.0), item);
            column([row([]).height(20.0), list.height(80.0)]).into_element()
        });
        test.app.find("'1'").scroll(0.0, 60.0);
        assert_eq!(test.light(10.0, 50.0), 255);
        test.set(1);
        test.wait(50);
        between(20, test.light(10.0, 50.0), 235);
        test.wait(60);
        assert_eq!((test.light(10.0, 50.0), test.is_moving()), (0, false));
    }

    #[derive(Clone, Copy, PartialEq)]
    struct Ink(Color);

    #[test]
    fn another_theme_shows_at_once() {
        struct Inside;
        impl Component for Inside {
            type State = ();

            fn init(&self, _: &mut InitCx) {}

            fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
                let Ink(color) = *cx.find().unwrap();
                square(color)
                    .animate(transition(Animated::COLOR, even()))
                    .into_element()
            }
        }
        let mut test = show(|value, cx| {
            cx.provide(Ink(if value == 1 { WHITE } else { BLACK }));
            component(Inside).into_element()
        });
        test.set(1);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (255, false));
    }

    #[test]
    fn only_a_view_that_reads_it_heeds_reduced_motion() {
        let mut test = show(|value, cx| {
            let reduced = cx.window().reduced_motion;
            let heeded = if cx.read(&reduced) {
                Motion::NONE
            } else {
                even()
            };
            let line = |motion| {
                let space = row([]).width(if value % 2 == 1 { 40.0 } else { 0.0 });
                row([
                    space,
                    square(WHITE).animate(transition(Animated::POSITION, motion)),
                ])
            };
            column([line(even()), line(heeded)]).into_element()
        });
        let halfway = |test: &mut Test, value| {
            test.set(value);
            test.wait(50);
            let lit = [10.0, 30.0].map(|y| test.light(30.0, y));
            test.wait(60);
            lit
        };
        assert_eq!(halfway(&mut test, 1), [255, 255]);
        test.app.set_reduced_motion(true);
        assert_eq!(halfway(&mut test, 2), [255, 0]);
        test.app.set_reduced_motion(false);
        assert_eq!(halfway(&mut test, 3), [255, 255]);
    }

    #[test]
    fn keyframes_go_on_while_they_show() {
        let mut test = show(|value, _| {
            let bar = square(WHITE).animate(
                keyframes(Duration::from_millis(100))
                    .at(0.0, |f| f.travel(0.0, 0.0))
                    .at(1.0, |f| f.travel(1.0, 0.0))
                    .alternate(),
            );
            let away = if value == 1 { 200.0 } else { 0.0 };
            column([row([]).height(away).shrink(0.0), row([bar])]).into_element()
        });
        let at = |test: &mut Test, ms| {
            test.wait(ms);
            [10.0, 50.0, 90.0].map(|x| test.light(x, 10.0))
        };
        assert_eq!(at(&mut test, 0), [255, 0, 0]);
        assert_eq!(at(&mut test, 50), [0, 255, 0]);
        assert_eq!(at(&mut test, 48), [0, 0, 255]);
        assert_eq!(at(&mut test, 52), [0, 255, 0]);
        assert_eq!(test.app.motions(), (false, true));
        test.set(1);
        assert_eq!(test.app.motions(), (false, false));
        test.set(0);
        assert_eq!(test.app.motions(), (false, true));
    }

    #[test]
    fn a_mark_moves_to_another_child_and_along_with_its_own() {
        let mut test = show(|value, _| {
            let (space, chosen) = [(0.0, 1), (0.0, 2), (20.0, 2)][value as usize];
            let line = row([])
                .height(4.0)
                .background(WHITE)
                .absolute(Edges {
                    left: Some(0.0),
                    right: Some(0.0),
                    bottom: Some(0.0),
                    ..Edges::default()
                })
                .animate(transition(Animated::POSITION | Animated::SIZE, even()));
            let all = row([row([]).width(space), square(BLACK), square(BLACK)]);
            all.mark(chosen, line.into_element()).into_element()
        });
        let lit = |test: &mut Test| [5.0, 25.0, 45.0].map(|x| test.light(x, 18.0));
        assert_eq!(lit(&mut test), [255, 0, 0]);
        test.set(1);
        assert_eq!(lit(&mut test), [255, 0, 0]);
        test.wait(50);
        assert_eq!([5.0, 15.0, 35.0].map(|x| test.light(x, 18.0)), [0, 255, 0]);
        test.wait(60);
        assert_eq!(lit(&mut test), [0, 255, 0]);
        test.set(2);
        assert_eq!((lit(&mut test), test.is_moving()), ([0, 0, 255], false));
    }

    #[test]
    fn a_dialog_grows_and_fades_with_its_window() {
        let shown = state(false);
        let showing = shown.clone();
        let mut test = show(move |value, _| {
            showing.set(value == 1);
            let content = |_: &mut ViewCx| {
                square(RED)
                    .size(40.0, 40.0)
                    .animate(appear(even(), |f| f.opacity(0.0).scale(0.5)))
                    .animate(disappear(even(), |f| f.opacity(0.0)))
            };
            let ask = alert(content).scrim(|_| WHITE);
            row([]).opens(&showing, ask).into_element()
        });
        let panel = |test: &Test| {
            let panels = test.app.panels();
            let frame = panels.first().map(|&id| {
                let platform = test.app.platform();
                crate::platform::Platform::panel_frame(platform, WindowId(0), id).unwrap()
            });
            frame.map(|frame| frame.width)
        };
        test.set(1);
        assert_eq!(panel(&test), Some(20.0));
        assert_eq!(test.light(5.0, 5.0), 0);
        test.wait(50);
        assert!((panel(&test).unwrap() - 30.0).abs() < 0.1);
        between(20, test.light(5.0, 5.0), 235);
        test.wait(60);
        assert_eq!((panel(&test), test.light(5.0, 5.0)), (Some(40.0), 255));
        test.set(0);
        assert_eq!((test.app.count("alert"), shown.get()), (0, false));
        test.wait(50);
        assert_eq!(panel(&test), Some(40.0));
        between(20, test.light(5.0, 5.0), 235);
        test.wait(60);
        assert_eq!((panel(&test), test.light(5.0, 5.0)), (None, 0));
    }

    #[test]
    fn a_popover_fades_after_it_let_go() {
        let mut test = show(|_, _| {
            let list = |_: &mut ViewCx| {
                square(WHITE)
                    .label("list")
                    .animate(disappear(even(), |f| f.opacity(0.0)))
            };
            let opener = square(BLACK).label("opener").drop_down(list);
            column([opener, square(BLACK).label("behind").on_press(|_| {})]).into_element()
        });
        test.app.find("'opener'").click();
        let frame = test.app.find("'list'").frame();
        let middle = (frame.x + 10.0, frame.y + 10.0);
        assert_eq!(test.light(middle.0, middle.1), 255);
        test.app.key("escape");
        assert_eq!((test.app.count("'list'"), test.app.panels().len()), (0, 1));
        test.wait(50);
        between(20, test.light(middle.0, middle.1), 235);
        test.app.find("'opener'").click();
        assert_eq!((test.app.count("'list'"), test.app.panels().len()), (1, 1));
        test.app.key("escape");
        test.wait(110);
        assert_eq!((test.app.panels().len(), test.is_moving()), (0, false));
    }

    #[test]
    fn what_is_taken_away_with_the_one_around_it_goes_at_once() {
        let mut test = show(|value, _| {
            let inside = square(WHITE).animate(appear(even(), |f| f.opacity(0.0)));
            let mut all = row([]);
            if value == 0 {
                all = all.children([row([inside])]);
            }
            all.into_element()
        });
        test.set(1);
        assert_eq!((test.light(10.0, 10.0), test.is_moving()), (0, false));
    }
}
