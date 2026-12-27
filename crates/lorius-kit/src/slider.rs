/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ops::RangeInclusive;
use std::rc::Rc;

use lorius_gfx::{Color, Rect, Size};
use lorius_ui::{
    Arrange, Built, Children, Common, Condition, EventCx, Flex, Interact, InteractExt, Interaction,
    Look, Paint, PaintExt, Slide, SlideExt, Style, ViewCx, Widget, arranged, row, style,
};

use crate::made::{Part, made};
use crate::theme::{Theme, control, face, fainter, off, rim, soft, theme};

const TRACK: f32 = 3.0;
const THUMB: Size = Size {
    width: 11.0,
    height: 15.0,
};
const LEAST_WIDTH: f32 = 60.0;

type ChangeHandler = Rc<dyn Fn(f32, &mut EventCx)>;

#[derive(Clone)]
pub struct Slider {
    common: Common,
    look: Look,
    interaction: Interaction,
    slide: Slide,
    on_change: Option<ChangeHandler>,
}

/// A thumb to move between the ends of `range`, at `value`, which the view keeps up to date from
/// [`on_change`](Slider::on_change).
pub fn slider(value: f32, range: RangeInclusive<f32>) -> Rc<Slider> {
    Rc::new(Slider {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        slide: Slide {
            value,
            min: *range.start(),
            max: *range.end(),
            step: 0.0,
            thumb: THUMB.width,
        },
        on_change: None,
    })
}

impl Slider {
    /// Sets only values this far apart, from the start of the range on, and its end.
    pub fn step(mut self: Rc<Self>, step: f32) -> Rc<Self> {
        Rc::make_mut(&mut self).slide.step = step;
        self
    }

    /// Runs with each new value while the user moves the thumb.
    pub fn on_change(
        mut self: Rc<Self>,
        handler: impl Fn(f32, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_change = Some(Rc::new(handler));
        self
    }
}

impl Paint for Slider {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Interact for Slider {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl Widget for Slider {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let dress = made(&theme(cx), Part::Slider, |theme| Rc::new(Dress::new(theme)));
        let parts = Parts {
            fraction: self.slide.fraction(),
            ..dress.parts
        };
        let slide = Slide {
            thumb: parts.thumb.width,
            ..self.slide
        };
        let children = [&dress.track, &dress.filled, &dress.thumb];
        let [track, filled, thumb] = children.map(|style| part(style.clone()));
        let mut element = arranged(parts, [track, filled, thumb])
            .style(dress.whole.clone())
            .look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        let on_change = self.on_change.clone();
        element
            .state_source()
            .on_slide(slide, move |value, cx| {
                if let Some(handler) = &on_change {
                    handler(value, cx);
                }
            })
            .into()
    }
}

/// The styles of what a slider is made of.
struct Dress {
    /// At the start of the range.
    parts: Parts,
    whole: Style,
    track: Style,
    filled: Style,
    thumb: Style,
}

impl Dress {
    fn new(theme: &Theme) -> Self {
        let styles = &theme.slider;
        let track = styles.track.layout.height.unwrap_or(TRACK);
        let parts = Parts {
            fraction: 0.0,
            track,
            filled: styles.filled.layout.height.unwrap_or(track),
            thumb: Size {
                width: styles.thumb.layout.width.unwrap_or(THUMB.width),
                height: styles.thumb.layout.height.unwrap_or(THUMB.height),
            },
        };
        let height = theme.control.layout.height.or(control().layout.height);
        let (well, accent) = (theme.colors.well, theme.colors.accent);
        let off = off(theme);
        Self {
            whole: style()
                .min_width(LEAST_WIDTH)
                .height(height.unwrap_or(parts.thumb.height))
                .style(styles.whole.clone()),
            track: groove(theme, parts.track, well, well).style(styles.track.clone()),
            filled: groove(theme, parts.filled, accent, off).style(styles.filled.clone()),
            thumb: thumb(theme, off).style(styles.thumb.clone()),
            parts,
        }
    }
}

/// An empty box that changes with the part it is in.
pub(crate) fn part(style: Style) -> Rc<Flex> {
    let all = [
        Condition::HOVER_WITHIN,
        Condition::HOVERED,
        Condition::SELECTED,
        Condition::PRESSED,
        Condition::FOCUS_WITHIN,
        Condition::FOCUSED,
        Condition::FOCUS_VISIBLE,
        Condition::DISABLED,
    ];
    let all = all.into_iter().fold(Condition::NONE, |all, c| all | c);
    row([]).style(style).inherit_state(all)
}

fn groove(theme: &Theme, height: f32, color: Color, off: Color) -> Style {
    let gloss = theme.gloss;
    let faint = fainter(gloss.flat, 0.5);
    style()
        .radius(height / 2.0)
        .background(color)
        .border(gloss.rim, rim(gloss.flat, gloss.flat))
        .when(Condition::DISABLED, |v| {
            v.background(off).border(gloss.rim, rim(faint, faint))
        })
}

pub(crate) fn thumb(theme: &Theme, off: Color) -> Style {
    let (accent, gloss) = (theme.colors.accent, theme.gloss);
    let hovered = |color| fainter(color, 1.6);
    let faint = fainter(gloss.line, 0.5);
    soft(theme)
        .radius(4.0)
        .background(face(gloss.thumb, gloss.sheen))
        .border(gloss.rim, rim(gloss.glint, gloss.line))
        .when(Condition::HOVERED, |v| {
            v.border(gloss.rim, rim(hovered(gloss.glint), hovered(gloss.line)))
        })
        .when(Condition::FOCUS_VISIBLE, |v| {
            v.border(gloss.focus_rim, rim(accent, accent))
        })
        .when(Condition::DISABLED, |v| {
            v.background(face(off, [0.0; 3]))
                .border(gloss.rim, rim(faint, faint))
        })
}

/// The track, its filled part up to the middle of the thumb, and the thumb.
struct Parts {
    fraction: f32,
    /// Heights.
    track: f32,
    filled: f32,
    thumb: Size,
}

impl Arrange for Parts {
    fn measure(&self, _: Option<f32>, _: Option<f32>, _: &mut Children) -> Size {
        Size {
            width: LEAST_WIDTH,
            height: self.thumb.height.max(self.track).max(self.filled),
        }
    }

    fn place(&self, size: Size, children: &mut Children) {
        let thumb = self.fraction * (size.width - self.thumb.width).max(0.0);
        let centered = |x, width, height| Rect::new(x, (size.height - height) / 2.0, width, height);
        children.place(0, centered(0.0, size.width, self.track));
        let filled = thumb + self.thumb.width / 2.0;
        children.place(1, centered(0.0, filled, self.filled));
        children.place(2, centered(thumb, self.thumb.width, self.thumb.height));
    }
}
