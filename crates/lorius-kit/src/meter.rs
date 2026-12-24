/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use lorius_ui::{Built, Common, ElementExt, Look, Paint, PaintExt, ViewCx, Widget, row, style};

use crate::theme::{rim, theme};

const HEIGHT: f32 = 7.0;

pub struct Meter {
    common: Common,
    look: Look,
    fraction: f32,
}

/// A bar filled as far as `fraction` says, from 0 to 1.
pub fn meter(fraction: f32) -> Box<Meter> {
    Box::new(Meter {
        common: Common::default(),
        look: Look::default(),
        // `clamp` would let what is no number through.
        fraction: if fraction > 0.0 {
            fraction.min(1.0)
        } else {
            0.0
        },
    })
}

impl Paint for Meter {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl Widget for Meter {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let styles = &theme.meter;
        let flat = theme.gloss.flat;
        let track = style()
            .height(HEIGHT)
            .min_width(60.0)
            .radius(HEIGHT / 2.0)
            .clip()
            .background(theme.colors.well)
            .border(theme.gloss.rim, rim(flat, flat))
            .style(styles.track.clone());
        let share = |of: f32| style().basis(0.0).grow(of);
        let filled = share(self.fraction)
            .background(theme.colors.accent)
            .style(styles.filled.clone());
        row([
            row([]).style(filled),
            row([]).style(share(1.0 - self.fraction)),
        ])
        .style(track)
        .look(self.look)
        .role("meter")
        .value(&format!("{:.0}%", self.fraction * 100.0))
        .into()
    }
}
