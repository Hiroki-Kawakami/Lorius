/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::hash::Hash;
use std::rc::Rc;

use lorius_gfx::Color;
use lorius_ui::lorius_strings as strings;
use lorius_ui::{
    Align, Animated, Built, Button, Common, Component, Condition, DataReceived, DropAt, DropEffect,
    Edges, Element, ElementExt, EventCx, Icon, InitCx, Insets, Interact, InteractExt, Interaction,
    IntoText, Justify, Look, Paint, PaintExt, PointerKind, SharedText, State, Style, TextStyle,
    ViewCx, Visual, Widget, column, component, icon, row, state, strip_tab, style, tab_strip, text,
    transition,
};

use crate::made::{Part, made};
use crate::slider::part;
use crate::theme::{TabStyles, Theme, off, rim, soft, theme};

type Handler = Rc<dyn Fn(&mut EventCx)>;
type ChangeHandler<K> = Rc<dyn Fn(K, &mut EventCx)>;
type ReorderHandler<K> = Rc<dyn Fn(K, Option<K>, &mut EventCx)>;
type EffectHandler = Rc<dyn Fn(&DataReceived, &DropAt) -> DropEffect>;
type DropHandler = Rc<dyn Fn(&DataReceived, &DropAt, &mut EventCx)>;

/// The sides of the button that closes a tab, and of the dot of what is not saved.
const CLOSE: f32 = 16.0;
const UNSAVED: f32 = 6.0;
const GAP: f32 = 5.0;
/// How wide the line is where what is dragged would go.
pub(crate) const DROP_LINE: f32 = 2.0;
/// How much farther in the name starts where the dot can show before it.
const MARKED: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Joined,
    Underlined,
    Filled,
}

/// The styles of tabs of a kind.
pub(crate) struct Dress {
    pub(crate) whole: Style,
    pub(crate) tab: Style,
    fill: Style,
    mark: Style,
    unsaved: Style,
}

impl Dress {
    /// With those of the theme, `over`, the last of which wins.
    pub(crate) fn new(theme: &Theme, kind: Kind, over: &[&TabStyles]) -> Self {
        let (colors, gloss) = (&theme.colors, theme.gloss);
        let chosen = match kind {
            Kind::Joined | Kind::Underlined => colors.ink,
            Kind::Filled => colors.accent.mix(colors.ink, 0.35),
        };
        let hovered = match kind {
            Kind::Joined => gloss.face_hovered.alpha(gloss.face_hovered.a / 2.0),
            Kind::Underlined | Kind::Filled => gloss.face_hovered,
        };
        // The dot has the color of the name.
        let inked = |ink: fn(Visual, Color) -> Visual| {
            let chosen = move |v| ink(v, chosen);
            soft(theme)
                .when(Condition::NONE, |v| ink(v, colors.ink_secondary))
                .when(Condition::HOVER_WITHIN, |v| ink(v, colors.ink))
                .when(Condition::SELECTED, chosen)
                .when(Condition::PRESSED, |v| ink(v, colors.ink))
                .when(Condition::SELECTED | Condition::PRESSED, chosen)
                .when(Condition::DISABLED, |v| ink(v, colors.ink_faint))
        };
        let fill = soft(theme)
            .when(Condition::HOVER_WITHIN, |v| v.background(hovered))
            .when(Condition::PRESSED, |v| v.background(gloss.face_pressed))
            .when(Condition::FOCUS_VISIBLE, |v| {
                v.border(gloss.focus_rim, rim(colors.accent, colors.accent))
            })
            .when(Condition::DISABLED, |v| v.background(Color::TRANSPARENT));
        let whole = style().height(theme.control.layout.height.unwrap_or(24.0) + 6.0);
        let mut dress = Self {
            whole,
            tab: inked(Visual::foreground)
                .padding_xy(10.0, 0.0)
                .text_style(TextStyle {
                    weight: 500,
                    ..theme.text
                }),
            fill: match kind {
                Kind::Joined => fill.absolute(edges(0.0, 0.0)),
                Kind::Underlined | Kind::Filled => fill.absolute(edges(2.0, 4.0)).radius(4.0),
            },
            mark: style()
                .height(2.0)
                .background(colors.accent)
                .when(Condition::DISABLED, |v| v.background(off(theme))),
            unsaved: inked(Visual::background)
                .size(UNSAVED, UNSAVED)
                .radius(UNSAVED / 2.0),
        };
        match kind {
            Kind::Joined => {
                let shown = |v: Visual| v.background(colors.surface);
                dress.whole = dress.whole.background(colors.strip);
                dress.fill = dress
                    .fill
                    .when(Condition::SELECTED, shown)
                    .when(Condition::SELECTED | Condition::PRESSED, shown);
                dress.mark = dress.mark.absolute(Edges {
                    right: Some(1.0),
                    bottom: None,
                    ..edges(0.0, 0.0)
                });
            }
            Kind::Underlined => {
                let moves = Animated::POSITION | Animated::SIZE;
                dress.mark = dress
                    .mark
                    .radius(1.0)
                    .absolute(Edges {
                        top: None,
                        ..edges(2.0, 0.0)
                    })
                    .animate(transition(moves, theme.motion.slide));
            }
            Kind::Filled => {
                let tint = |strength| move |v: Visual| v.background(colors.accent.alpha(strength));
                dress.fill = dress
                    .fill
                    .when(Condition::SELECTED, tint(0.22))
                    .when(Condition::SELECTED | Condition::HOVER_WITHIN, tint(0.32))
                    .when(Condition::SELECTED | Condition::PRESSED, tint(0.4));
                dress.mark = style().absolute(edges(0.0, 0.0));
            }
        }
        for styles in over {
            dress.whole = dress.whole.style(styles.whole.clone());
            dress.tab = dress.tab.style(styles.tab.clone());
            dress.fill = dress.fill.style(styles.fill.clone());
            dress.mark = dress.mark.style(styles.mark.clone());
            dress.unsaved = dress.unsaved.style(styles.unsaved.clone());
        }
        dress
    }

    fn of_tabs(theme: &Rc<Theme>, kind: Kind) -> Rc<Self> {
        made(theme, Part::TabsDress(kind), |theme| {
            let styles = &theme.tabs;
            let own = match kind {
                Kind::Joined => &styles.joined,
                Kind::Underlined => &styles.underlined,
                Kind::Filled => &styles.filled,
            };
            Rc::new(Self::new(theme, kind, &[&styles.all, own]))
        })
    }

    pub(crate) fn fill(&self) -> Element {
        part(self.fill.clone())
    }

    pub(crate) fn mark(&self) -> Element {
        part(self.mark.clone())
    }
}

pub(crate) fn edges(x: f32, y: f32) -> Edges {
    Edges {
        left: Some(x),
        top: Some(y),
        right: Some(x),
        bottom: Some(y),
    }
}

#[derive(Clone)]
pub struct Tab<K> {
    common: Common,
    look: Look,
    interaction: Interaction,
    id: K,
    name: SharedText,
    icon: Option<Icon>,
    unsaved: Option<bool>,
    on_close: Option<Handler>,
    kind: Kind,
    /// Goes to the tab.
    choose: Option<Handler>,
    /// The end at which a dragged tab would go.
    gap: Option<End>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Left,
    Right,
}

/// One of the [`tabs`], which stands for `id` and says `name`. It is as wide as what is in it, up
/// to 176 points unless [`max_width`](ElementExt::max_width) says otherwise. With a
/// [`min_width`](ElementExt::min_width), it shrinks to that before the tabs scroll.
pub fn tab<K>(id: K, name: impl IntoText) -> Rc<Tab<K>> {
    Rc::new(Tab {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        id,
        name: name.into_text(),
        icon: None,
        unsaved: None,
        on_close: None,
        kind: Kind::Joined,
        choose: None,
        gap: None,
    })
}

impl<K: Clone> Tab<K> {
    /// Shows `icon` before the name.
    pub fn icon(mut self: Rc<Self>, icon: Icon) -> Rc<Self> {
        Rc::make_mut(&mut self).icon = Some(icon);
        self
    }

    /// Whether to show a dot for what is not saved. `false` keeps the room for it, so that the
    /// tab stays as wide.
    pub fn unsaved(mut self: Rc<Self>, unsaved: bool) -> Rc<Self> {
        Rc::make_mut(&mut self).unsaved = Some(unsaved);
        self
    }

    /// Gives the tab a button to close it, which shows while the tab is selected or the pointer
    /// is on it. Runs when that or the middle button clicks; the view takes the tab away.
    pub fn on_close(mut self: Rc<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).on_close = Some(Rc::new(handler));
        self
    }
}

impl<K: Clone + 'static> Paint for Tab<K> {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl<K: Clone + 'static> Interact for Tab<K> {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl<K: Clone + 'static> Widget for Tab<K> {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let dress = Dress::of_tabs(&theme, self.kind);
        let mut look = dress.tab.clone();
        let condition = self.interaction.condition();
        let is_selected = condition.contains(Condition::SELECTED);
        let is_unsaved = self.unsaved == Some(true);

        // What is set for the padding is for the content, and not for what is behind that.
        let padding = look.layout.padding.take().unwrap_or(Insets::ZERO);
        let marked = self.on_close.is_some() || self.unsaved.is_some();
        let (left, right) = match (marked, self.on_close.is_some()) {
            (false, _) => (0.0, 0.0),
            (true, false) => (MARKED, MARKED),
            (true, true) => (MARKED, CLOSE),
        };
        let inside = Insets {
            left: padding.left + left,
            right: padding.right + right,
            ..padding
        };

        let mut shown: Vec<Element> = Vec::new();
        shown.extend(self.icon.map(|shown| -> Element { icon(shown) }));
        let is_disabled = condition.contains(Condition::DISABLED);
        if !self.name.as_str().is_empty() {
            let name = text(self.name.clone()).without_colors(is_disabled);
            let name = name.max_lines(1).shrink(1.0);
            shown.push(if marked { name.grow(1.0) } else { name });
        }
        let content = row([])
            .children(shown)
            .padding_insets(inside)
            .gap(GAP)
            .align(Align::Center)
            .justify(Justify::Center)
            .grow(1.0)
            .shrink(1.0);
        let mut layers: Vec<Element> = vec![dress.fill(), content];
        if is_unsaved {
            let at = Edges {
                left: Some(inside.left - GAP - UNSAVED),
                right: None,
                ..edges(0.0, 0.0)
            };
            layers.push(centered(part(dress.unsaved.clone()), at));
        }
        let on_close = self.on_close.clone();
        if let Some(close) = on_close.filter(|_| !is_disabled) {
            let choose = self.choose.clone().filter(|_| !is_selected);
            let at = Edges {
                left: None,
                right: Some(padding.right - GAP),
                ..edges(0.0, 0.0)
            };
            layers.push(centered(close_button(&theme, close, choose), at));
        }
        if self.kind == Kind::Joined {
            let line = row([]).width(1.0).background(theme.colors.line);
            layers.push(line.absolute(Edges {
                left: None,
                ..edges(0.0, 0.0)
            }));
        }

        if let Some(end) = self.gap {
            let line = row([]).width(DROP_LINE).background(theme.colors.accent);
            layers.push(line.absolute(match end {
                End::Left => Edges {
                    right: None,
                    ..edges(0.0, 0.0)
                },
                End::Right => Edges {
                    left: None,
                    ..edges(0.0, 0.0)
                },
            }));
        }

        let mut element = row([]).children(layers).max_width(176.0);
        if look.layout.min_width.is_some() {
            element = element.shrink(1.0);
        }
        if is_unsaved {
            element = element.value("unsaved");
        }
        element = element.style(look).look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        element
            .label(self.name.as_str())
            .state_source()
            .inherit_state(Condition::FOCUS_VISIBLE)
            .into()
    }
}

fn centered(shown: Element, at: Edges) -> Element {
    row([shown]).align(Align::Center).absolute(at)
}

/// With `choose`, a finger only goes to the tab, whose button it cannot see.
fn close_button(theme: &Rc<Theme>, close: Handler, choose: Option<Handler>) -> Element {
    let look = made(theme, Part::Close, |theme| {
        let colors = &theme.colors;
        let shown = |v: Visual| v.opacity(1.0);
        soft(theme)
            .size(CLOSE, CLOSE)
            .align(Align::Center)
            .justify(Justify::Center)
            .radius(4.0)
            .opacity(0.0)
            .foreground(colors.ink_secondary)
            .when(Condition::HOVER_WITHIN, shown)
            .when(Condition::SELECTED, shown)
            .when(Condition::HOVERED, |v| {
                v.foreground(colors.ink)
                    .background(theme.gloss.face_pressed)
            })
    });
    row([icon(theme.icons.close).size(11.0, 11.0)])
        .style(look)
        .role("button")
        .label(strings::close())
        .inherit_state(Condition::HOVER_WITHIN | Condition::SELECTED)
        .on_click(move |click, cx| match &choose {
            Some(choose) if click.pointer == PointerKind::Touch => choose(cx),
            _ if matches!(click.button, Button::Primary | Button::Middle) => close(cx),
            _ => {}
        })
}

#[derive(Clone)]
pub struct Tabs<K> {
    common: Common,
    look: Look,
    interaction: Interaction,
    active: K,
    tabs: Vec<Rc<Tab<K>>>,
    kind: Kind,
    /// What is before the tabs, after them and at the end.
    placed: [Vec<Element>; 3],
    on_change: Option<ChangeHandler<K>>,
    on_reorder: Option<ReorderHandler<K>>,
    drop_effect: Option<EffectHandler>,
    on_drop: Option<DropHandler>,
}

/// `tabs` side by side, of which the one for `active` is selected and joins what is below. No two
/// are for the same ID. The app shows what the tab stands for, and keeps `active` up to date from
/// [`on_change`](Tabs::on_change). For a few choices with nothing to close, see
/// [`Segmented::underlined`](crate::Segmented::underlined).
pub fn tabs<K: Clone + Eq + Hash + 'static>(
    active: K,
    tabs: impl IntoIterator<Item = Rc<Tab<K>>>,
) -> Rc<Tabs<K>> {
    Rc::new(Tabs {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        active,
        tabs: tabs.into_iter().collect(),
        kind: Kind::Joined,
        placed: Default::default(),
        on_change: None,
        on_reorder: None,
        drop_effect: None,
        on_drop: None,
    })
}

impl<K: Clone> Tabs<K> {
    /// Has a line under the tab that is selected.
    pub fn underlined(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).kind = Kind::Underlined;
        self
    }

    /// Fills the tab that is selected with the accent.
    pub fn filled(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).kind = Kind::Filled;
        self
    }

    /// Runs with the ID of another tab when the user goes to it.
    pub fn on_change(mut self: Rc<Self>, handler: impl Fn(K, &mut EventCx) + 'static) -> Rc<Self> {
        Rc::make_mut(&mut self).on_change = Some(Rc::new(handler));
        self
    }

    /// Lets the user drag tabs to another place, and runs with the ID of the one to move and of
    /// the one to put it before, or `None` to put it last.
    pub fn on_reorder(
        mut self: Rc<Self>,
        handler: impl Fn(K, Option<K>, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_reorder = Some(Rc::new(handler));
        self
    }

    /// Takes what is dropped from elsewhere, such as a tab of other tabs. A line shows the place
    /// that [`DropAt::index`] tells.
    pub fn on_drop(
        mut self: Rc<Self>,
        handler: impl Fn(&DataReceived, &DropAt, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_drop = Some(Rc::new(handler));
        self
    }

    /// Tells what dropping what is held over the tabs would do, also for one of them that is to
    /// go to another place. No line shows for what is refused.
    pub fn drop_effect(
        mut self: Rc<Self>,
        effect: impl Fn(&DataReceived, &DropAt) -> DropEffect + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).drop_effect = Some(Rc::new(effect));
        self
    }

    /// Elements before the tabs. They stay where they are while the tabs scroll, as do those
    /// [after](Self::after) the tabs and [at the end](Self::trailing).
    pub fn leading<const N: usize>(mut self: Rc<Self>, elements: [Element; N]) -> Rc<Self> {
        Rc::make_mut(&mut self).placed[0] = elements.into();
        self
    }

    /// Elements right after the last tab.
    pub fn after<const N: usize>(mut self: Rc<Self>, elements: [Element; N]) -> Rc<Self> {
        Rc::make_mut(&mut self).placed[1] = elements.into();
        self
    }

    /// Elements at the right end.
    pub fn trailing<const N: usize>(mut self: Rc<Self>, elements: [Element; N]) -> Rc<Self> {
        Rc::make_mut(&mut self).placed[2] = elements.into();
        self
    }
}

impl<K: Clone + Eq + Hash + 'static> Paint for Tabs<K> {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl<K: Clone + Eq + Hash + 'static> Interact for Tabs<K> {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl<K: Clone + Eq + Hash + 'static> Widget for Tabs<K> {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        component(View(self.clone())).into()
    }
}

struct View<K>(Tabs<K>);

impl<K: Clone + Eq + Hash + 'static> Component for View<K> {
    /// Before which tab a dragged one would go.
    type State = State<Option<usize>>;

    fn init(&self, _: &mut InitCx) -> Self::State {
        state(None)
    }

    fn view(&self, gap: &Self::State, cx: &mut ViewCx) -> Element {
        let this = &self.0;
        let theme = theme(cx);
        let kind = this.kind;
        let disabled = this.interaction.condition().contains(Condition::DISABLED);
        let on_change = this.on_change.clone();
        let (shown, count) = (cx.read(gap), this.tabs.len());
        let tabs = this.tabs.iter().cloned().enumerate().map(|(at, mut tab)| {
            let own = Rc::make_mut(&mut tab);
            own.kind = kind;
            own.gap = match shown {
                Some(before) if before == at => Some(End::Left),
                Some(before) if before == count && at + 1 == count => Some(End::Right),
                _ => None,
            };
            own.choose = on_change.clone().map(|handler| -> Handler {
                let id = own.id.clone();
                Rc::new(move |cx| handler(id.clone(), cx))
            });
            if disabled {
                tab = tab.disabled(true);
            }
            let is_enabled = !tab.interaction.condition().contains(Condition::DISABLED);
            let close = tab.on_close.clone().filter(|_| is_enabled);
            let tab = strip_tab(tab.id.clone(), tab);
            match close {
                Some(close) => tab.on_close(move |cx| close(cx)),
                None => tab,
            }
        });
        let dress = Dress::of_tabs(&theme, kind);
        let (gap, asked) = (gap.clone(), this.drop_effect.clone());
        let mut strip = tab_strip(this.active.clone(), tabs)
            .mark(dress.mark())
            .drop_effect(move |data, at| {
                let effect = asked.as_ref().map_or(at.effect, |asked| asked(data, at));
                if effect != DropEffect::Refuse {
                    let moves =
                        |&to: &usize| at.from.is_none_or(|from| to != from && to != from + 1);
                    at.show(&gap, at.index.filter(moves));
                }
                effect
            });
        if let Some(handler) = this.on_drop.clone() {
            strip = strip.on_drop(move |data, at, cx| handler(data, at, cx));
        }
        if let Some(handler) = on_change.clone() {
            strip = strip.on_change(move |id, cx| handler(id, cx));
        }
        if let Some(handler) = this.on_reorder.clone() {
            strip = strip.on_reorder(move |id, before, cx| handler(id, before, cx));
        }
        let [leading, after, trailing] = this.placed.clone().map(|elements| -> Element {
            if elements.is_empty() {
                return row([]);
            }
            row([])
                .children(elements)
                .gap(4.0)
                .padding_xy(4.0, 0.0)
                .align(Align::Center)
                .style(theme.tabs.placed.clone())
        });
        let strip = strip
            .leading([leading])
            .after([after])
            .trailing([trailing])
            .grow(1.0);
        // First, so that the tab that joins what is below covers it.
        let line = row([]).height(1.0).background(theme.colors.line);
        let line = line.absolute(Edges {
            top: None,
            ..edges(0.0, 0.0)
        });
        let mut element = column([line, strip])
            .style(dress.whole.clone())
            .look(this.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = this.interaction.clone();
        element
    }
}
