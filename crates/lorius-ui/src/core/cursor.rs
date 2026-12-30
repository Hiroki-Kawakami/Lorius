/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The shape of the mouse pointer.

use lorius_gfx::Point;

use crate::core::tree::{NodeKind, Tree};

/// A shape of the mouse pointer, as the system draws it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "automation", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "automation", serde(rename_all = "snake_case"))]
pub enum Cursor {
    #[default]
    Arrow,
    /// Over text to select.
    Text,
    /// Over a link.
    Hand,
    Crosshair,
    NotAllowed,
    /// Over a line between columns that can be moved.
    ResizeColumn,
    /// Over a line between rows that can be moved.
    ResizeRow,
    /// Over the edge of a box that changes its size.
    ResizeFrame(Grip),
    /// Over content that can be taken hold of and moved, such as a map.
    Grab,
    /// While such content moves.
    Grabbing,
    /// While something is dragged that is copied where it is dropped. It shows by itself.
    DragCopy,
    /// The same for something that is linked to.
    DragLink,
}

/// Where a box is taken hold of to change its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "automation", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "automation", serde(rename_all = "snake_case"))]
pub enum Grip {
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    TopLeft,
}

impl Tree {
    pub(crate) fn cursor_at(&self, point: Point) -> Cursor {
        let path = self.path_at(point);
        if self.holds_bar() || self.bar_at(&path, point).is_some() {
            Cursor::Arrow
        } else {
            self.cursor_on(&path)
        }
    }

    /// The shape over the last node of `path`, each inside the one before.
    pub(crate) fn cursor_on(&self, path: &[usize]) -> Cursor {
        let selects = path
            .last()
            .is_some_and(|&index| self.text_of(index).is_some() && self.is_selectable(index));
        let mut on_control = false;
        for &index in path.iter().rev() {
            let node = self.node(index);
            if let Some(cursor) = node.on.cursor {
                return cursor;
            }
            if selects && node.on.selectable {
                return Cursor::Text;
            }
            if let NodeKind::Field(_) = node.kind {
                return if on_control || node.is_disabled() {
                    Cursor::Arrow
                } else {
                    Cursor::Text
                };
            }
            // What a popover belongs to is not under the pointer.
            if self.is_popover(index) {
                break;
            }
            on_control |= node.is_control();
        }
        Cursor::Arrow
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use std::rc::Rc;
    use std::time::Duration;

    use lorius_gfx::Point;

    use crate::automation::{TestApp, open};
    use crate::platform::{Pointer, PointerButton, WindowEvent};
    use crate::*;

    type View = dyn Fn(&State<Cursor>, &mut ViewCx) -> Element;

    struct Page(Rc<View>);

    impl Component for Page {
        type State = State<Cursor>;

        fn init(&self, _: &mut InitCx) -> State<Cursor> {
            state(Cursor::Grab)
        }

        fn view(&self, cursor: &State<Cursor>, cx: &mut ViewCx) -> Element {
            (self.0)(cursor, cx)
        }
    }

    fn show(view: impl Fn(&State<Cursor>, &mut ViewCx) -> Element + 'static) -> TestApp {
        open(Page(Rc::new(view)), 300.0, 200.0)
    }

    fn over(app: &mut TestApp, target: &str) -> Cursor {
        app.find(target).hover();
        app.cursor()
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

    #[test]
    fn text_that_can_be_selected_shows_so_by_itself() {
        let mut app = show(|_, _| {
            let clear = row([]).label("clear").size(16.0, 16.0).on_click(|_, _| {});
            column([
                text("plain").into_element(),
                text_input("typed")
                    .placeholder("name")
                    .trailing(clear)
                    .into_element(),
                text_input("off").disabled(true).into_element(),
                column([
                    text("chosen").into_element(),
                    row([text("pressed")]).on_click(|_, _| {}).into_element(),
                    row([]).label("blank").height(10.0).into_element(),
                ])
                .selectable()
                .into_element(),
            ])
        });
        assert_eq!(over(&mut app, "text 'plain'"), Cursor::Arrow);
        assert_eq!(over(&mut app, "text-input 'name'"), Cursor::Text);
        assert_eq!(over(&mut app, "'clear'"), Cursor::Arrow);
        assert_eq!(over(&mut app, "text-input disabled"), Cursor::Arrow);
        assert_eq!(over(&mut app, "text 'chosen'"), Cursor::Text);
        assert_eq!(over(&mut app, "'pressed'"), Cursor::Arrow);
        assert_eq!(over(&mut app, "'blank'"), Cursor::Arrow);
    }

    #[test]
    fn the_innermost_shape_that_was_set_shows() {
        let mut app = show(|_, _| {
            let button = |name: &str| row([]).label(name).size(40.0, 20.0).on_click(|_, _| {});
            column([
                button("inherits"),
                button("off").cursor(Cursor::NotAllowed).disabled(true),
                text("chosen").selectable().cursor(Cursor::Crosshair),
            ])
            .cursor(Cursor::Hand)
        });
        assert_eq!(over(&mut app, "'inherits'"), Cursor::Hand);
        assert_eq!(over(&mut app, "'off'"), Cursor::NotAllowed);
        assert_eq!(over(&mut app, "text 'chosen'"), Cursor::Crosshair);
        app.send(WindowEvent::PointerLeft);
        assert_eq!(app.cursor(), Cursor::Arrow);
    }

    #[test]
    fn a_popover_does_not_take_the_shape_of_what_opened_it() {
        let mut app = show(|_, _| {
            row([])
                .label("ground")
                .size(200.0, 100.0)
                .cursor(Cursor::Hand)
                .context_menu(|_| row([]).label("menu").size(50.0, 50.0))
        });
        app.find("'ground'").secondary_click();
        assert_eq!(over(&mut app, "'menu'"), Cursor::Arrow);
    }

    #[test]
    fn what_is_pressed_keeps_its_shape() {
        let mut app = show(|cursor, cx| {
            let held = cursor.clone();
            column([
                row([])
                    .height(50.0)
                    .cursor(cx.read(cursor))
                    .on_drag(move |drag, _| {
                        held.set(match drag.phase {
                            DragPhase::End => Cursor::Grab,
                            _ => Cursor::Grabbing,
                        });
                    })
                    .into_element(),
                text("chosen").selectable().height(50.0).into_element(),
                row([])
                    .height(50.0)
                    .cursor(Cursor::Crosshair)
                    .into_element(),
            ])
        });
        app.send(WindowEvent::PointerMoved(mouse(10.0, 10.0)));
        assert_eq!(app.cursor(), Cursor::Grab);
        app.send(WindowEvent::PointerDown(button(10.0, 10.0)));
        assert_eq!(app.cursor(), Cursor::Grabbing);
        app.send(WindowEvent::PointerMoved(mouse(10.0, 120.0)));
        assert_eq!(app.cursor(), Cursor::Grabbing);
        app.send(WindowEvent::PointerUp(button(10.0, 120.0)));
        assert_eq!(app.cursor(), Cursor::Crosshair);
        app.send(WindowEvent::PointerDown(button(10.0, 55.0)));
        app.send(WindowEvent::PointerMoved(mouse(10.0, 120.0)));
        assert_eq!(app.cursor(), Cursor::Text);
        app.send(WindowEvent::PointerLeft);
        assert_eq!(app.cursor(), Cursor::Text);
        app.send(WindowEvent::PointerUp(button(10.0, 500.0)));
        assert_eq!(app.cursor(), Cursor::Arrow);
    }

    #[test]
    fn the_shape_follows_what_comes_under_a_resting_pointer() {
        let mut app = show(|_, _| {
            let content = column([
                row([]).height(100.0).cursor(Cursor::Hand),
                row([]).height(500.0).cursor(Cursor::Crosshair),
            ]);
            scroll(Direction::Column, content).label("page")
        });
        app.send(WindowEvent::PointerMoved(mouse(50.0, 50.0)));
        assert_eq!(app.cursor(), Cursor::Hand);
        app.send(WindowEvent::Scroll {
            position: Point { x: 50.0, y: 50.0 },
            delta: Point { x: 0.0, y: -80.0 },
            precise: false,
            momentum: false,
        });
        assert_eq!(app.cursor(), Cursor::Crosshair);
    }

    #[test]
    fn a_scrollbar_over_text_shows_the_arrow_until_it_fades() {
        let mut app = show(|_, _| text_area("line\n".repeat(50)).height(100.0));
        let bar = Point { x: 294.0, y: 10.0 };
        app.send(WindowEvent::PointerMoved(Pointer::mouse(bar)));
        assert_eq!(app.cursor(), Cursor::Text);
        app.send(WindowEvent::Scroll {
            position: bar,
            delta: Point { x: 0.0, y: -5.0 },
            precise: false,
            momentum: false,
        });
        assert_eq!(app.cursor(), Cursor::Arrow);
        app.advance(Duration::from_secs(2));
        assert_eq!(app.cursor(), Cursor::Arrow, "it stays under the pointer");
        app.send(WindowEvent::PointerMoved(mouse(100.0, 10.0)));
        app.advance(Duration::from_secs(2));
        app.send(WindowEvent::PointerMoved(Pointer::mouse(bar)));
        assert_eq!(app.cursor(), Cursor::Text);
    }

    #[test]
    fn a_finger_changes_no_shape() {
        let mut app = show(|_, _| row([]).label("ground").height(50.0).cursor(Cursor::Hand));
        app.find("'ground'").tap();
        assert_eq!(app.cursor(), Cursor::Arrow);
    }
}
