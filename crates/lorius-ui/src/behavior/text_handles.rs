/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The handles below the ends of text selected with a finger, which move them.

use lorius_gfx::{Point, Rect};

use crate::core::geometry::RectExt;
use crate::core::tree::{Tree, touch_area};

pub(crate) const HANDLE_RADIUS: f32 = 6.0;

/// An end of the selected text, and the handle below it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Handle {
    pub(crate) starts: bool,
    pub(crate) x: f32,
    /// Of the text.
    pub(crate) top: f32,
    pub(crate) bottom: f32,
}

impl Handle {
    pub(crate) fn circle(&self) -> Rect {
        let size = 2.0 * HANDLE_RADIUS;
        Rect::new(self.x - HANDLE_RADIUS, self.bottom, size, size)
    }
}

impl Tree {
    /// The field whose selection has handles, and those that show.
    pub(crate) fn handles(&self) -> Option<(usize, Vec<Handle>)> {
        let index = self.focused_field().filter(|_| self.touch_last)?;
        let field = self.field(index)?;
        let selection = field.edit.selection();
        if selection.is_empty() || field.edit.marked().is_some() {
            return None;
        }
        let shaped = field.shaped.as_ref()?;
        let node = self.node(index);
        let view = node.frame.inset(node.padding);
        let shown = self.shown_part(index).intersection(view);
        let baseline = view.y + shaped.baseline(view.height);
        let ends = [(true, selection.start), (false, selection.end)];
        let handles = ends.into_iter().map(|(starts, at)| Handle {
            starts,
            x: view.x - field.scroll + shaped.caret_x(at),
            top: baseline - shaped.ascent,
            bottom: baseline + shaped.descent,
        });
        let middle = view.y + view.height / 2.0;
        let shows = |handle: &Handle| {
            // The caret at the end of the text is right at the edge.
            shown.x - 1.0 <= handle.x
                && handle.x <= shown.x + shown.width + 1.0
                && shown.y <= middle
                && middle <= shown.y + shown.height
        };
        Some((index, handles.filter(shows).collect()))
    }

    /// The field of the handle a finger at `point` takes hold of, whose end of the selection
    /// the caret moves to, and how far from the finger that is.
    pub(crate) fn grab_handle(&mut self, point: Point) -> Option<(usize, Point)> {
        let (field, handles) = self.handles()?;
        let away = |handle: &Handle| {
            let circle = handle.circle().center();
            (circle.x - point.x).hypot(circle.y - point.y)
        };
        let grabbed = handles
            .into_iter()
            .filter(|handle| touch_area(handle.circle()).contains(point))
            .min_by(|a, b| away(a).total_cmp(&away(b)))?;
        self.take_end(field, grabbed.starts);
        let by = Point {
            x: grabbed.x - point.x,
            y: (grabbed.top + grabbed.bottom) / 2.0 - point.y,
        };
        Some((field, by))
    }
}
