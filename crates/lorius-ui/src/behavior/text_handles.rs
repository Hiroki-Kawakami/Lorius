/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The handles below the ends of text selected with a finger, which move them.

use lorius_gfx::{Point, Rect};

use crate::core::geometry::RectExt;
use crate::core::tree::{Tree, touch_area};
use crate::text::lines::Spot;

pub(crate) const HANDLE_RADIUS: f32 = 6.0;

/// An end of the selected text, and the handle below it, as the frame of `node` is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Handle {
    pub(crate) node: usize,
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
    /// The field or text whose selection has handles, and those that show.
    pub(crate) fn handles(&self) -> Option<(usize, Vec<Handle>)> {
        if !self.touch_last {
            return None;
        }
        let [start, end] = match self.focused_field() {
            Some(index) => {
                let edit = &self.field(index)?.edit;
                let selection = edit.selection();
                if selection.is_empty() || edit.marked().is_some() {
                    return None;
                }
                [(index, selection.start), (index, selection.end)]
            }
            None => self.text_selection.as_ref()?.ends()?,
        };
        let ends = [(true, start), (false, end)];
        let handles = ends
            .into_iter()
            .filter_map(|(starts, (index, at))| self.handle(index, at, starts));
        Some((start.0, handles.collect()))
    }

    /// The handle at offset `at` of field or text `index`, if that shows.
    fn handle(&self, index: usize, at: usize, starts: bool) -> Option<Handle> {
        let node = self.node(index);
        let (lines, origin) = node.lines()?;
        let ends_line = !starts;
        let caret = lines.caret(Spot { at, ends_line }).moved(origin);
        let shown = self.shown_part(index);
        let shown = shown.intersection(node.frame.inset(node.padding));
        let middle = caret.y + caret.height / 2.0;
        // The caret at the end of the text is right at the edge.
        let shows = shown.x - 1.0 <= caret.x
            && caret.x <= shown.x + shown.width + 1.0
            && shown.y <= middle
            && middle <= shown.y + shown.height;
        shows.then_some(Handle {
            node: index,
            starts,
            x: caret.x,
            top: caret.y,
            bottom: caret.y + caret.height,
        })
    }

    /// The field or text of the handle a finger at `point` takes hold of, whose end of the
    /// selection is the one that moves then, and how far from the finger that is.
    pub(crate) fn grab_handle(&mut self, point: Point) -> Option<(usize, Point)> {
        let (index, handles) = self.handles()?;
        let away = |handle: &Handle| {
            let circle = self.mapping_of(handle.node).rect(handle.circle());
            let circle = circle.center();
            (circle.x - point.x).hypot(circle.y - point.y)
        };
        let reaches = |handle: &Handle| {
            let mapping = self.mapping_of(handle.node);
            let point = mapping.inverse().point(point);
            touch_area(handle.circle(), mapping.scale()).contains(point)
        };
        let grabbed = handles
            .into_iter()
            .filter(reaches)
            .min_by(|a, b| away(a).total_cmp(&away(b)))?;
        let end = self.mapping_of(grabbed.node).point(Point {
            x: grabbed.x,
            y: (grabbed.top + grabbed.bottom) / 2.0,
        });
        self.take_end(index, grabbed.starts);
        let by = Point {
            x: end.x - point.x,
            y: end.y - point.y,
        };
        Some((index, by))
    }
}
