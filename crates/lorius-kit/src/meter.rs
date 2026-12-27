/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::rc::Rc;

use lorius_gfx::LinearGradient;
use lorius_ui::{
    Built, Common, ElementExt, Look, Paint, PaintExt, ViewCx, Widget, keyframes, row, style,
};

use crate::made::{Part, made};
use crate::theme::{rim, theme};

const HEIGHT: f32 = 7.0;
/// The share of the width that the bar going to and fro takes.
const BAR: f32 = 0.4;
/// How much of its front does not fade.
const HEAD: f32 = 16.0;

#[derive(Clone)]
pub struct Meter {
    common: Common,
    look: Look,
    fraction: Option<f32>,
}

/// A bar filled as far as `fraction` says, from 0 to 1. With `None`, for what goes on without
/// telling how far it is, a short bar goes to and fro, past both ends.
pub fn meter(fraction: impl Into<Option<f32>>) -> Rc<Meter> {
    // `clamp` would let what is no number through.
    let within = |f: f32| if f > 0.0 { f.min(1.0) } else { 0.0 };
    Rc::new(Meter {
        common: Common::default(),
        look: Look::default(),
        fraction: fraction.into().map(within),
    })
}

impl Paint for Meter {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Widget for Meter {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let styles = &theme.meter;
        let track = made(&theme, Part::MeterTrack, |theme| {
            let flat = theme.gloss.flat;
            style()
                .height(HEIGHT)
                .min_width(60.0)
                .radius(HEIGHT / 2.0)
                .clip()
                .background(theme.colors.well)
                .border(theme.gloss.rim, rim(flat, flat))
                .style(theme.meter.track.clone())
        });
        let share = |of: f32| style().basis(0.0).grow(of);
        let accent = theme.colors.accent;
        let mut element = match self.fraction {
            Some(fraction) => row([
                row([])
                    .background(accent)
                    .style(share(fraction))
                    .style(styles.filled.clone()),
                row([]).style(share(1.0 - fraction)),
            ])
            .value(&format!("{:.0}%", fraction * 100.0)),
            None => {
                let clear = accent.alpha(0.0);
                let stops = [(0.0, clear), (0.0, clear), (0.0, accent), (1.0, accent)];
                let tail = LinearGradient::new(90.0, &stops).ends_within(HEAD);
                let mut bar = row([])
                    .background(tail)
                    .radius(HEIGHT / 2.0)
                    .style(share(BAR));
                let motion = theme.motion.meter;
                if !motion.duration.is_zero() {
                    // From the middle to just out of sight.
                    let out = (0.5 + BAR / 2.0) / (1.0 - BAR);
                    let to_and_fro = keyframes(motion.duration * 2)
                        .at(0.0, |f| f.travel(-out, 0.0))
                        .at(0.5, |f| f.travel(out, 0.0))
                        .at(0.5, |f| f.travel(out, 0.0).rotate(180.0))
                        .at(1.0, |f| f.travel(-out, 0.0).rotate(180.0))
                        .easing(motion.easing);
                    bar = bar.animate(to_and_fro);
                }
                let side = || row([]).style(share((1.0 - BAR) / 2.0));
                row([side(), bar.style(styles.filled.clone()), side()])
            }
        };
        element = element.style(track).look(self.look.clone());
        element.role("meter").into()
    }
}
