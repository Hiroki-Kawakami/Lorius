/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Which edges of a region a node reaches, and so what lies over it there. It follows from the
//! structure of the tree alone, never from coordinates: those depend on the padding it decides.

use crate::core::geometry::{Insets, SafeArea, Sides};
use crate::core::layout::align_across;
use crate::core::style::{Align, Direction, Justify};
use crate::core::tree::{NodeKind, Tree};
use crate::platform::Controls;

/// What lies over the edges a node reaches; zero on the sides it does not reach.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Reach {
    pub(crate) area: SafeArea,
    /// The window buttons over the top.
    pub(crate) controls: Controls,
    /// How far down the system lies over the top for now.
    pub(crate) covered: f32,
}

impl Reach {
    pub(crate) fn only(self, sides: Sides) -> Self {
        let control = |side, value| {
            if sides.contains(side | Sides::TOP) {
                value
            } else {
                0.0
            }
        };
        Self {
            area: SafeArea {
                hidden: self.area.hidden.only(sides),
                margin: self.area.margin.only(sides),
            },
            controls: Controls {
                leading: control(Sides::LEFT, self.controls.leading),
                trailing: control(Sides::RIGHT, self.controls.trailing),
            },
            covered: control(Sides::TOP, self.covered),
        }
    }

    pub(crate) fn covered_by(self, cover: SafeArea) -> Self {
        Self {
            area: SafeArea {
                hidden: self.area.hidden.zip(cover.hidden, |a, b| a + b),
                margin: self.area.margin.zip(cover.margin, f32::max),
            },
            ..self
        }
    }

    /// `padding` made to keep clear of what lies over `sides`.
    pub(crate) fn padding(self, padding: Insets, sides: Sides) -> Insets {
        let area = self.only(sides).area;
        area.hidden
            .zip(padding.zip(area.margin, f32::max), |hidden, room| {
                hidden + room
            })
    }
}

impl Tree {
    /// The padding of node `index`, which reaches `reach`, and what those inside it reach.
    pub(crate) fn insets(&self, index: usize, reach: Reach) -> (Insets, Reach) {
        let node = self.node(index);
        let layout = &node.layout;
        let reach = layout.cover.map_or(reach, |cover| reach.covered_by(cover));
        let own = layout.padding.unwrap_or_default();
        let applied = match layout.safe_area {
            Some(sides) => sides,
            None if node.scrolls() => Sides::ALL,
            None => Sides::NONE,
        };
        let mut padding = reach.padding(own, applied);
        let mut left = padding.zero_sides().without(applied);
        if let NodeKind::Flex {
            title_bar: true, ..
        } = node.kind
        {
            padding.left = padding.left.max(reach.controls.leading);
            padding.right = padding.right.max(reach.controls.trailing);
            left = left.without(Sides::TOP);
        }
        padding.right += node.over_bar;
        (padding, reach.only(left))
    }

    /// What each of `children`, those in the flow of `index`, reaches of what `reach` is for the
    /// content of `index`. Where it `wraps`, sizes decide which are at an edge, so none counts as
    /// there.
    pub(crate) fn child_reaches(
        &self,
        index: usize,
        direction: Direction,
        wraps: bool,
        children: &[usize],
        reach: Reach,
    ) -> Vec<Reach> {
        if wraps || reach == Reach::default() {
            return vec![Reach::default(); children.len()];
        }
        let layout = &self.node(index).layout;
        let (start, end, cross_start, cross_end) = match direction {
            Direction::Row => (Sides::LEFT, Sides::RIGHT, Sides::TOP, Sides::BOTTOM),
            Direction::Column => (Sides::TOP, Sides::BOTTOM, Sides::LEFT, Sides::RIGHT),
        };
        let filled = children
            .iter()
            .any(|&c| self.node(c).layout.grow.unwrap_or(0.0) > 0.0);
        let (from_start, to_end) = match layout.justify.unwrap_or_default() {
            _ if filled => (true, true),
            Justify::Start => (true, false),
            Justify::Center => (false, false),
            Justify::End => (false, true),
            Justify::SpaceBetween => (true, children.len() > 1),
        };
        let last = children.len().wrapping_sub(1);
        let sides_of = |(position, &child): (usize, &usize)| {
            let node = self.node(child);
            let own = &node.layout;
            let mut sides = Sides::NONE;
            if position == 0 && from_start {
                sides = sides | start;
            }
            if position == last && to_end {
                sides = sides | end;
            }
            let (fixed, max) = match direction {
                Direction::Row => (own.height, own.max_height),
                Direction::Column => (own.width, own.max_width),
            };
            let sized = fixed.is_some()
                || max.is_some()
                || own.aspect_ratio.is_some()
                || self.keeps_size(child);
            sides
                | match align_across(direction, layout, own) {
                    Align::Stretch if !sized => cross_start | cross_end,
                    Align::Baseline if direction == Direction::Row => Sides::NONE,
                    Align::Stretch | Align::Start | Align::Baseline => cross_start,
                    Align::Center => Sides::NONE,
                    Align::End => cross_end,
                }
        };
        children
            .iter()
            .enumerate()
            .map(|child| reach.only(sides_of(child)))
            .collect()
    }

    /// What an absolute child reaches: the edges it is placed right at.
    pub(crate) fn absolute_reach(&self, child: usize, reach: Reach) -> Reach {
        let edges = self.node(child).layout.absolute.unwrap_or_default();
        let at = |edge: Option<f32>, side| {
            if edge.is_some_and(|distance| distance <= 0.0) {
                side
            } else {
                Sides::NONE
            }
        };
        reach.only(
            at(edges.left, Sides::LEFT)
                | at(edges.top, Sides::TOP)
                | at(edges.right, Sides::RIGHT)
                | at(edges.bottom, Sides::BOTTOM),
        )
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use lorius_gfx::Color;

    use crate::automation::{TestApp, open_window};
    use crate::render::title_bar_color;
    use crate::*;

    const RED: Color = Color::rgb(0xff0000);
    const GREEN: Color = Color::rgb(0x00ff00);
    const BLUE: Color = Color::rgb(0x0000ff);

    /// A title bar over each of two regions side by side, and one further down.
    struct Split(State<&'static str>);

    impl Component for Split {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), _: &mut ViewCx) -> Element {
            let press = |name: &'static str| {
                let pressed = self.0.clone();
                row([])
                    .label(name)
                    .size(20.0, 20.0)
                    .on_press(move |_| pressed.set(name))
            };
            row([
                column([
                    title_bar([press("left")]).label("left bar").foreground(RED),
                    press("under left").height(60.0),
                ])
                .width(100.0),
                column([
                    title_bar([press("right")])
                        .label("right bar")
                        .background(GREEN)
                        .foreground(BLUE),
                    press("under right").height(60.0),
                    title_bar([]).label("low bar"),
                ])
                .background(RED)
                .grow(1.0),
            ])
        }
    }

    fn show() -> (TestApp, State<&'static str>) {
        let pressed = state("");
        let split = window("Split", Split(pressed.clone())).size(200.0, 200.0);
        let mut app = open_window(split.hidden_title_bar(40.0));
        app.set_controls(Controls {
            leading: 0.0,
            trailing: 30.0,
        });
        (app, pressed)
    }

    #[test]
    fn title_bars_at_the_top_give_way_over_the_content() {
        let (mut app, pressed) = show();
        app.set_covered_top(50.0);
        for bar in ["'left bar'", "'right bar'"] {
            assert_eq!(app.find(bar).frame().y, 50.0);
            assert_eq!(app.find(bar).frame().height, 40.0);
        }
        assert_eq!(app.find("'under right'").frame().y, 40.0);
        assert_eq!(app.find("'low bar'").frame().y, 100.0);
        app.find("'right'").click();
        assert_eq!(pressed.get(), "right");
        app.find("'left'").click();
        assert_eq!(pressed.get(), "left");

        app.set_covered_top(0.0);
        assert_eq!(app.find("'left bar'").frame().y, 0.0);
        app.find("'under left'").click();
        assert_eq!(pressed.get(), "under left");
    }

    #[test]
    fn a_title_bar_that_gave_way_shows_over_the_content() {
        let (mut app, _) = show();
        app.set_covered_top(50.0);
        let [before, bar, after] = app.colors([(150.0, 45.0), (150.0, 55.0), (150.0, 95.0)]);
        assert_eq!((before[1], before[2]), (0, 255));
        assert_eq!((bar[1], bar[2]), (255, 0));
        assert_eq!((after[1], after[2]), (0, 255));
    }

    #[test]
    fn window_buttons_look_as_the_title_bar_under_them() {
        let (app, _) = show();
        assert_eq!(title_bar_color(&app.first_window().tree), BLUE);
    }
}
