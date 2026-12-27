/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::any::{Any, TypeId};
use std::hash::Hash;
use std::rc::Rc;

use lorius_gfx::Color;

use crate::behavior::choose::{Choose, ChooseExt};
use crate::core::carry::Receive;
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{
    Built, Common, Element, ElementExt, Interact, InteractExt, Interaction, Paint, Unshare, Widget,
    row, spacer,
};
use crate::core::scroll::scroll;
use crate::core::scrollbar::Scrollbars;
use crate::core::style::{Align, Condition, Direction, Look, PaintExt};
use crate::platform::Button;

type Handler = Rc<dyn Fn(&mut EventCx)>;
type ChangeHandler<K> = Rc<dyn Fn(K, &mut EventCx)>;
type ReorderHandler<K> = Rc<dyn Fn(K, Option<K>, &mut EventCx)>;

/// A tab of a [`tab_strip`].
#[derive(Clone)]
pub struct StripTab<K> {
    id: K,
    element: Rc<dyn Interact>,
    on_close: Option<Handler>,
}

/// `element` as the tab that stands for `id`. While it is
/// [`disabled`](InteractExt::disabled), it cannot be chosen.
pub fn strip_tab<K>(id: K, element: Rc<impl Interact>) -> StripTab<K> {
    StripTab {
        id,
        element,
        on_close: None,
    }
}

impl<K> StripTab<K> {
    /// Runs when the middle button clicks the tab. What else closes it is up to the element.
    pub fn on_close(mut self, handler: impl Fn(&mut EventCx) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

#[derive(Clone)]
pub struct TabStrip<K> {
    common: Common,
    look: Look,
    interaction: Interaction,
    active: K,
    tabs: Vec<StripTab<K>>,
    sides: [Vec<Element>; 3],
    on_change: Option<ChangeHandler<K>>,
    on_reorder: Option<ReorderHandler<K>>,
    line: (f32, Color),
    mark: Option<Element>,
}

/// `tabs` side by side. Where they lack room, those with a [`min_width`](ElementExt::min_width)
/// shrink to that, and then they scroll. The one whose ID is `active` is
/// [`selected`](InteractExt::selected), and comes into view when that changes. No two have the
/// same ID. What a tab stands for is shown by the app.
///
/// The tabs together take the focus from Tab, and the arrow keys, Home and End choose among them.
/// Meanwhile the one chosen can [`inherit`](InteractExt::inherit_state) `FOCUS_VISIBLE`. The
/// context in the keymap is `Tabs`.
pub fn tab_strip<K: Clone + Eq + Hash + 'static>(
    active: K,
    tabs: impl IntoIterator<Item = StripTab<K>>,
) -> Rc<TabStrip<K>> {
    Rc::new(TabStrip {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        active,
        tabs: tabs.into_iter().collect(),
        sides: Default::default(),
        on_change: None,
        on_reorder: None,
        line: (2.0, Color::rgb(0x3d7eff)),
        mark: None,
    })
}

impl<K: Clone> TabStrip<K> {
    /// Runs with the ID of another tab when the user goes to it: as the button goes down on it,
    /// with a tap or with a key.
    pub fn on_change(mut self: Rc<Self>, handler: impl Fn(K, &mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).on_change = Some(Rc::new(handler));
        self
    }

    /// Lets the user drag tabs to another place, and runs with the ID of the one to move and of
    /// the one to put it before, or `None` to put it last. A finger holds a tab first, as it
    /// scrolls otherwise. Escape gives up.
    pub fn on_reorder(
        mut self: Rc<Self>,
        handler: impl Fn(K, Option<K>, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_reorder = Some(Rc::new(handler));
        self
    }

    /// How thick the line is that shows where a dragged tab would go, and its color.
    pub fn drop_line(mut self: Rc<Self>, width: f32, color: Color) -> Rc<Self> {
        Rc::make_mut(&mut self).line = (width, color);
        self
    }

    /// Lays `element` over the tab that is active, as [`Flex::mark`](crate::Flex::mark) does.
    pub fn mark(mut self: Rc<Self>, element: Element) -> Rc<Self> {
        Rc::make_mut(&mut self).mark = Some(element);
        self
    }

    /// Elements before the tabs. Like those [after](Self::after) them and
    /// [at the end](Self::trailing), they neither shrink nor scroll.
    pub fn leading<const N: usize>(mut self: Rc<Self>, elements: [Element; N]) -> Rc<Self> {
        Rc::make_mut(&mut self).sides[0] = elements.into();
        self
    }

    /// Elements right after the last tab.
    pub fn after<const N: usize>(mut self: Rc<Self>, elements: [Element; N]) -> Rc<Self> {
        Rc::make_mut(&mut self).sides[1] = elements.into();
        self
    }

    /// Elements at the end of the strip.
    pub fn trailing<const N: usize>(mut self: Rc<Self>, elements: [Element; N]) -> Rc<Self> {
        Rc::make_mut(&mut self).sides[2] = elements.into();
        self
    }
}

impl<K: Clone + Eq + Hash + 'static> Paint for TabStrip<K> {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl<K: Clone + Eq + Hash + 'static> Interact for TabStrip<K> {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

/// Whether putting the one of `ids` at `from` before `before` moves it.
fn moves<K: PartialEq>(ids: &[K], from: usize, before: Option<&K>) -> bool {
    before != ids.get(from) && before != ids.get(from + 1)
}

/// Takes one of `ids`, which are side by side, to put it elsewhere among them.
pub(crate) fn receive<K: Clone + Eq + 'static>(
    ids: Rc<[K]>,
    line: (f32, Color),
    handler: ReorderHandler<K>,
) -> Receive {
    let on_drop = move |tab: &dyn Any, before: Option<&dyn Any>, cx: &mut EventCx| {
        let before = before.and_then(<dyn Any>::downcast_ref::<K>);
        let from = ids.iter().position(|id| Some(id) == tab.downcast_ref());
        if let Some(from) = from.filter(|&from| moves(&ids, from, before)) {
            handler(ids[from].clone(), before.cloned(), cx);
        }
    };
    Receive {
        takes: TypeId::of::<K>(),
        own: true,
        direction: Direction::Row,
        line,
        on_drop: Box::new(on_drop),
    }
}

impl<K: Clone + Eq + Hash + 'static> Widget for TabStrip<K> {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let mut parts = self.clone();
        let ids: Rc<[K]> = self.tabs.iter().map(|tab| tab.id.clone()).collect();
        let is_enabled = |tab: &mut StripTab<K>| {
            let condition = Unshare::unshare(&mut tab.element)
                .interaction_mut()
                .condition;
            !condition.contains(Condition::DISABLED)
        };
        let choose = Choose {
            chosen: ids.iter().position(|id| *id == self.active),
            enabled: parts.tabs.iter_mut().map(is_enabled).collect(),
        };
        let tell = {
            let (ids, chosen) = (Rc::clone(&ids), choose.chosen);
            let on_change = parts.on_change;
            move |at: usize, cx: &mut EventCx| {
                if let Some(handler) = on_change.as_ref().filter(|_| chosen != Some(at)) {
                    handler(ids[at].clone(), cx);
                }
            }
        };
        let mut tabs: Vec<Element> = Vec::new();
        for (at, tab) in parts.tabs.into_iter().enumerate() {
            let mut element = tab.element.key(&tab.id).selected(choose.chosen == Some(at));
            let common = Unshare::unshare(&mut element).common_mut();
            common.role.get_or_insert_with(|| "tab".into());
            if common.layout.min_width.is_some() {
                common.layout.shrink.get_or_insert(1.0);
            }
            if let Some(close) = tab.on_close {
                element = element.on_click(move |click, cx| {
                    if click.button == Button::Middle {
                        close(cx);
                    }
                });
            }
            let tell = tell.clone();
            let on = Unshare::unshare(&mut element).interaction_mut();
            on.on_down = Some(Rc::new(move |_, cx| tell(at, cx)));
            on.shows_selected = true;
            if self.on_reorder.is_some() {
                on.gives = Some(Rc::new(tab.id.clone()));
                on.slot = Some(Rc::new(tab.id));
            }
            tabs.push(element);
        }
        let mut tabs = row([]).children(tabs);
        if let Some((chosen, mark)) = choose.chosen.zip(parts.mark) {
            tabs = tabs.mark(chosen, mark);
        }
        let line = scroll(Direction::Row, tabs)
            .any_wheel()
            .shrinks()
            .scrollbars(Scrollbars::Hidden)
            .role("tab-list")
            .shrink(1.0)
            .state_source()
            .on_choose(choose, tell)
            .key_context("Tabs");
        let [leading, after, trailing] = parts
            .sides
            .map(|elements| row([]).children(elements).align(Align::Center));
        if let Some(handler) = parts.on_reorder {
            let receive = receive(ids, self.line, handler);
            parts.interaction.receives = Some(Rc::new(receive));
        }
        let mut strip = row([leading, line, after, spacer(), trailing]).look(parts.look);
        *Rc::make_mut(&mut strip).interaction_mut() = parts.interaction;
        strip.into()
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use std::time::Duration;

    use lorius_gfx::Point;

    use super::*;
    use crate::automation::{TestApp, open};
    use crate::platform::{Gesture, Hold, Pointer, PointerButton, WindowEvent};
    use crate::*;

    #[derive(Clone)]
    struct Files {
        open: State<Vec<char>>,
        active: State<char>,
        log: State<String>,
        menu: bool,
    }

    impl Component for Files {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
            let Files {
                open, active, log, ..
            } = self;
            let tabs = cx.read(open).into_iter().map(|name| {
                let (closing, menu) = (log.clone(), log.clone());
                let mut element = row([])
                    .width(50.0)
                    .label(&name.to_string())
                    .background(Color::rgb(0x808080));
                if self.menu {
                    element = element
                        .on_secondary_click(move |_, _| menu.update(|log| log.push_str("menu ")));
                }
                strip_tab(name, element.disabled(name == 'x'))
                    .on_close(move |_| closing.update(|log| log.push_str("close ")))
            });
            let (all, choosing, telling) = (open.clone(), active.clone(), log.clone());
            let strip = tab_strip(cx.read(active), tabs)
                .on_change(move |name, _| choosing.set(name))
                .on_reorder(move |name, before, _| {
                    telling.update(|log| log.push_str(&format!("{name}:{before:?} ")));
                    all.update(|all| {
                        all.retain(|&n| n != name);
                        let at = before.and_then(|b| all.iter().position(|&n| n == b));
                        all.insert(at.unwrap_or(all.len()), name);
                    });
                })
                .leading([row([]).width(10.0).label("leading")])
                .after([row([]).width(20.0).label("after")])
                .trailing([row([]).width(30.0).label("trailing")])
                .height(30.0);
            column([strip])
        }
    }

    impl Files {
        fn new(names: &str) -> Self {
            Self {
                open: state(names.chars().collect()),
                active: state('a'),
                log: state(String::new()),
                menu: false,
            }
        }

        fn show(&self, width: f32) -> TestApp {
            open(self.clone(), width, 100.0)
        }

        fn names(&self) -> String {
            self.open.get().iter().collect()
        }
    }

    fn pointer(kind: PointerKind, x: f32, y: f32) -> Pointer {
        Pointer {
            kind,
            id: 1,
            position: Point { x, y },
        }
    }

    fn mouse(x: f32, y: f32) -> Pointer {
        pointer(PointerKind::Mouse, x, y)
    }

    fn finger(x: f32, y: f32) -> Pointer {
        pointer(PointerKind::Touch, x, y)
    }

    fn with(button: Button, pointer: Pointer) -> PointerButton {
        PointerButton {
            pointer,
            button,
            modifiers: Modifiers::default(),
            count: 1,
        }
    }

    fn down(pointer: Pointer) -> WindowEvent {
        WindowEvent::PointerDown(with(Button::Primary, pointer))
    }

    fn up(pointer: Pointer) -> WindowEvent {
        WindowEvent::PointerUp(with(Button::Primary, pointer))
    }

    fn x_of(app: &mut TestApp, name: &str) -> f32 {
        app.find(&format!("'{name}'")).frame().x
    }

    #[test]
    fn a_tab_is_chosen_as_the_button_goes_down() {
        let files = Files::new("abx");
        let mut app = files.show(400.0);
        assert!(app.find("tab 'a'").is("selected"));
        app.send(down(mouse(80.0, 15.0)));
        assert_eq!(files.active.get(), 'b');
        app.send(up(mouse(80.0, 15.0)));
        app.send(down(mouse(130.0, 15.0)));
        app.send(up(mouse(130.0, 15.0)));
        assert_eq!(files.active.get(), 'b', "the third is disabled");
    }

    #[test]
    fn the_middle_button_closes() {
        let files = Files::new("ab");
        let mut app = files.show(400.0);
        let press = with(Button::Middle, mouse(80.0, 15.0));
        app.send(WindowEvent::PointerDown(press));
        app.send(WindowEvent::PointerUp(press));
        assert_eq!((&*files.log.get(), files.active.get()), ("close ", 'a'));
    }

    #[test]
    fn keys_choose_from_one_stop_of_the_focus() {
        let files = Files::new("axbc");
        let mut app = files.show(400.0);
        app.key("tab");
        assert!(app.find("tab-list").is("focused"));
        app.key("right");
        assert_eq!(files.active.get(), 'b');
        app.key("end");
        assert_eq!(files.active.get(), 'c');
        app.key("right");
        app.key("left");
        assert_eq!(files.active.get(), 'b');
        app.key("home");
        assert_eq!(files.active.get(), 'a');
    }

    #[test]
    fn only_the_tabs_scroll_and_the_one_chosen_shows() {
        let files = Files::new("abcdefg");
        let mut app = files.show(160.0);
        let around = |app: &mut TestApp| ["leading", "after", "trailing"].map(|n| x_of(app, n));
        assert_eq!(around(&mut app), [0.0, 110.0, 130.0]);
        app.find("tab-list").scroll(0.0, 30.0);
        assert_eq!(x_of(&mut app, "a"), -20.0);
        app.find("tab-list").scroll(-10.0, 0.0);
        assert_eq!(x_of(&mut app, "a"), -10.0);
        files.active.set('e');
        assert_eq!(x_of(&mut app, "e"), 60.0);
        files.active.set('a');
        assert_eq!(x_of(&mut app, "a"), 10.0);
        assert_eq!(around(&mut app), [0.0, 110.0, 130.0]);
    }

    #[test]
    fn a_dragged_tab_moves_when_it_is_let_go() {
        let files = Files::new("abcd");
        let mut app = files.show(400.0);
        app.send(down(mouse(20.0, 15.0)));
        app.send(WindowEvent::PointerMoved(mouse(22.0, 15.0)));
        app.send(WindowEvent::PointerMoved(mouse(130.0, 15.0)));
        assert_eq!(files.names(), "abcd");
        app.send(up(mouse(130.0, 15.0)));
        assert_eq!(
            (&*files.names(), &*files.log.get()),
            ("bacd", "a:Some('c') ")
        );
        app.send(down(mouse(20.0, 15.0)));
        app.send(WindowEvent::PointerMoved(mouse(300.0, 15.0)));
        app.send(up(mouse(300.0, 15.0)));
        assert_eq!(files.names(), "acdb");
    }

    #[test]
    fn a_copy_of_the_tab_follows_the_pointer() {
        let files = Files::new("abcd");
        let mut app = files.show(400.0);
        app.send(down(mouse(20.0, 15.0)));
        let mut picture = |x: f32, y: f32| {
            app.send(WindowEvent::PointerMoved(mouse(x, y)));
            let name = format!("lorius-carried-{}.png", std::process::id());
            let path = std::env::temp_dir().join(name);
            app.snapshot(&path);
            let picture = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            picture
        };
        // Where nothing takes it, only the copy shows.
        let [pressed, here, there] =
            [(20.0, 15.0), (130.0, 70.0), (180.0, 70.0)].map(|(x, y)| picture(x, y));
        assert!(pressed != here && here != there);
    }

    #[test]
    fn a_tab_stays_where_nothing_takes_it() {
        let files = Files::new("abcd");
        let mut app = files.show(400.0);
        let mut drag = |to: Pointer, key: Option<&str>| {
            app.send(down(mouse(20.0, 15.0)));
            app.send(WindowEvent::PointerMoved(to));
            if let Some(key) = key {
                app.key(key);
            }
            app.send(up(to));
        };
        drag(mouse(130.0, 80.0), None);
        drag(mouse(130.0, 15.0), Some("escape"));
        drag(mouse(70.0, 15.0), None);
        drag(mouse(12.0, 15.0), None);
        assert_eq!((&*files.names(), &*files.log.get()), ("abcd", ""));
    }

    #[test]
    fn a_tab_held_near_an_end_scrolls_there() {
        let files = Files::new("abcdefg");
        let mut app = files.show(160.0);
        app.send(down(mouse(20.0, 15.0)));
        app.send(WindowEvent::PointerMoved(mouse(108.0, 15.0)));
        app.advance(Duration::from_secs(2));
        assert_eq!(x_of(&mut app, "g"), 60.0);
        app.send(up(mouse(108.0, 15.0)));
        assert_eq!(files.names(), "bcdefga");
    }

    #[test]
    fn a_finger_scrolls_unless_it_held_the_tab() {
        let files = Files::new("abcdefg");
        let mut app = files.show(160.0);
        app.platform().send_gestures();
        app.send(down(finger(80.0, 15.0)));
        assert_eq!(app.platform().followed(), Some(Hold::AtOnce));
        app.send(WindowEvent::PointerMoved(finger(60.0, 15.0)));
        app.send(WindowEvent::Gesture(Gesture::SlideStart));
        let by = Point { x: -20.0, y: 0.0 };
        app.send(WindowEvent::Gesture(Gesture::Slide(by)));
        app.send(up(finger(60.0, 15.0)));
        assert_eq!((x_of(&mut app, "a"), files.active.get()), (-10.0, 'a'));

        app.send(down(finger(15.0, 15.0)));
        app.send(WindowEvent::Gesture(Gesture::Hold));
        app.send(WindowEvent::PointerMoved(finger(75.0, 15.0)));
        assert_eq!(files.names(), "abcdefg");
        app.send(up(finger(75.0, 15.0)));
        assert_eq!(files.names(), "bacdefg");
    }

    #[test]
    fn a_finger_that_held_and_did_not_move_asks_for_the_menu() {
        let mut files = Files::new("abc");
        files.menu = true;
        let mut app = files.show(400.0);
        app.find("tab 'b'").long_press();
        assert_eq!((&*files.log.get(), files.active.get()), ("menu ", 'b'));
        app.find("tab 'c'").tap();
        assert_eq!((&*files.log.get(), files.active.get()), ("menu ", 'c'));
    }
}
