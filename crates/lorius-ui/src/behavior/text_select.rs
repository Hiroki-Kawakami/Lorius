/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Text selected outside of fields, of which a window has one selection. It has nothing to do
//! with the focus.

use std::collections::HashMap;
use std::ops::Range;

use lorius_gfx::{Point, Rect};

use crate::behavior::edit::TextEdit;
use crate::core::geometry::RectExt;
use crate::core::tree::{NodeKind, Tree};

#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    node: usize,
    at: usize,
}

pub(crate) struct TextSelection {
    /// The window's root, a popover or an item of a collection, which it does not leave.
    scope: usize,
    /// Where it started, and where the pointer took it.
    anchor: Place,
    head: Place,
    /// The texts from one end to the other.
    order: Vec<usize>,
    /// What is selected of each.
    ranges: HashMap<usize, Range<usize>>,
}

impl TextSelection {
    pub(crate) fn involves(&self, index: usize) -> bool {
        self.scope == index || self.ranges.contains_key(&index)
    }

    pub(crate) fn range_in(&self, index: usize) -> Option<Range<usize>> {
        self.ranges
            .get(&index)
            .filter(|range| !range.is_empty())
            .cloned()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ranges.values().all(Range::is_empty)
    }

    /// Start first.
    pub(crate) fn ends(&self) -> Option<[(usize, usize); 2]> {
        let mut selected = self.order.iter().copied().filter(|index| {
            let range = self.ranges.get(index);
            range.is_some_and(|range| !range.is_empty())
        });
        let first = selected.next()?;
        let last = selected.next_back().unwrap_or(first);
        let (start, end) = (self.ranges[&first].start, self.ranges[&last].end);
        Some([(first, start), (last, end)])
    }
}

impl Tree {
    /// The popover node `index` is in, or the root.
    pub(crate) fn root_of(&self, index: usize) -> usize {
        let mut over = index;
        while let Some(parent) = self.node(over).parent.filter(|_| !self.is_popover(over)) {
            over = parent;
        }
        over
    }

    /// What a selection that starts in node `index` stays in.
    fn text_scope(&self, index: usize) -> usize {
        let mut at = index;
        while let Some(parent) = self.node(at).parent.filter(|_| !self.is_popover(at)) {
            if let NodeKind::Collection(_) = self.node(parent).kind {
                break;
            }
            at = parent;
        }
        at
    }

    /// Whether what is right in node `index` can be selected: not in what is pressed.
    pub(crate) fn is_selectable(&self, index: usize) -> bool {
        let mut marked = false;
        let mut around = Some(index);
        while let Some(at) = around {
            let node = self.node(at);
            if node.is_control() {
                return false;
            }
            marked |= node.on.selectable;
            if node.item.is_some() && !marked {
                return false;
            }
            around = node.parent.filter(|_| !self.is_popover(at));
        }
        marked
    }

    /// The texts of `scope` that can be selected, in order.
    fn selectable_texts(&self, scope: usize) -> Vec<usize> {
        fn visit(tree: &Tree, index: usize, marked: bool, texts: &mut Vec<usize>) {
            let node = tree.node(index);
            if node.is_control() {
                return;
            }
            let marked = node.on.selectable || (marked && node.item.is_none());
            match node.kind {
                NodeKind::Text(_) if marked && node.lines().is_some() => texts.push(index),
                // Each item is on its own.
                NodeKind::Collection(_) => {}
                _ => {
                    for &child in &node.children {
                        if !tree.is_popover(child) && !tree.is_hidden(child) {
                            visit(tree, child, marked, texts);
                        }
                    }
                }
            }
        }
        let outside = self.node(scope).parent.filter(|_| !self.is_popover(scope));
        let marked = outside.is_some_and(|outside| self.is_selectable(outside));
        let mut texts = Vec::new();
        visit(self, scope, marked, &mut texts);
        texts
    }

    /// Where the lines of text node `index` are, as its frame is, however much its box trims.
    fn text_box(&self, index: usize) -> Rect {
        let node = self.node(index);
        node.lines().map_or(node.frame, |(lines, origin)| {
            Rect::new(origin.x, origin.y, node.frame.width, lines.height)
        })
    }

    /// The place in `texts` nearest to `point`: in one beside it, before one above or below.
    fn place_near(&self, texts: &[usize], point: Point) -> Option<Place> {
        let away = |index: usize| {
            let frame = self.text_box(index);
            let mapping = self.mapping_of(index);
            let (point, scale) = (mapping.inverse().point(point), mapping.scale());
            let beyond = |at: f32, start: f32, length: f32| {
                (start - at).max(at - start - length).max(0.0) * scale
            };
            let x = beyond(point.x, frame.x, frame.width);
            (beyond(point.y, frame.y, frame.height), x)
        };
        let near = texts.iter().map(|&index| (away(index), index));
        let (_, node) = near.min_by(|((ay, ax), _), ((by, bx), _)| {
            let down = ay.total_cmp(by);
            down.then(ax.total_cmp(bx))
        })?;
        let frame = self.text_box(node);
        let point = self.point_at(node, point);
        let at = if point.y < frame.y {
            0
        } else if point.y >= frame.y + frame.height {
            self.text_of(node).map_or(0, str::len)
        } else {
            let (lines, origin) = self.node(node).lines()?;
            let inside = Point {
                x: point.x - origin.x,
                y: point.y - origin.y,
            };
            lines.spot_at(inside).at
        };
        Some(Place { node, at })
    }

    /// Whether a press at `point` selects text.
    pub(crate) fn selects_at(&self, point: Point) -> bool {
        self.text_at(point).is_some()
    }

    fn text_at(&self, point: Point) -> Option<(usize, Place)> {
        let index = self.path_at(point).last().copied()?;
        if !self.is_selectable(index) {
            return None;
        }
        let scope = self.text_scope(index);
        let place = self.place_near(&self.selectable_texts(scope), point)?;
        Some((scope, place))
    }

    fn set_text_selection(&mut self, scope: usize, anchor: Place, head: Place) {
        let texts = self.selectable_texts(scope);
        let position = |place: Place| texts.iter().position(|&index| index == place.node);
        let (Some(from), Some(to)) = (position(anchor), position(head)) else {
            self.clear_text_selection();
            return;
        };
        let ends = [(from, anchor.at), (to, head.at)];
        let ((first, start), (last, end)) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        let order = texts[first..=last].to_vec();
        let ranges = order.iter().enumerate().map(|(i, &index)| {
            let length = self.text_of(index).map_or(0, str::len);
            let start = if i == 0 { start } else { 0 };
            let end = if i + first == last { end } else { length };
            (index, start..end)
        });
        let ranges = ranges.collect();
        self.text_selection = Some(TextSelection {
            scope,
            anchor,
            head,
            order,
            ranges,
        });
        self.paint_dirty = true;
    }

    pub(crate) fn clear_text_selection(&mut self) {
        self.paint_dirty |= self.text_selection.take().is_some();
    }

    /// Starts to select at `point`, or with `extend` moves the end of what is selected there; a
    /// double press selects the word, a triple the paragraph. Returns the text pressed, `None`
    /// where nothing can be selected.
    pub(crate) fn text_press(&mut self, point: Point, count: u32, extend: bool) -> Option<usize> {
        let (scope, place) = self.text_at(point)?;
        let before = self.text_selection.take();
        let kept = before.filter(|s| extend && s.scope == scope);
        let (anchor, head) = if count < 2 {
            (kept.map_or(place, |s| s.anchor), place)
        } else {
            let mut edit = TextEdit::new(self.text_of(place.node)?);
            if count == 2 {
                edit.select_word(place.at);
            } else {
                edit.select_paragraph(place.at);
            }
            let Range { start, end } = edit.selection();
            (Place { at: start, ..place }, Place { at: end, ..place })
        };
        self.set_text_selection(scope, anchor, head);
        Some(place.node)
    }

    /// Moves the end of what is selected to `point`, but with `keep` not where it would leave
    /// nothing selected.
    pub(crate) fn text_extend(&mut self, point: Point, keep: bool) {
        let Some(&TextSelection { scope, anchor, .. }) = self.text_selection.as_ref() else {
            return;
        };
        let head = self.place_near(&self.selectable_texts(scope), point);
        if let Some(head) = head.filter(|&head| !keep || head != anchor) {
            self.set_text_selection(scope, anchor, head);
        }
    }

    /// Has the end that moves be the start or the end of what is selected.
    pub(crate) fn text_take_end(&mut self, start: bool) {
        if let Some(selection) = &mut self.text_selection
            && let Some([first, last]) = selection.ends()
        {
            let (anchor, head) = if start { (last, first) } else { (first, last) };
            let place = |(node, at)| Place { node, at };
            (selection.anchor, selection.head) = (place(anchor), place(head));
        }
    }

    /// Selects nothing any more after a press at `point`, unless that was in a menu or another
    /// popover over what is selected.
    pub(crate) fn text_leave(&mut self, point: Point) {
        let Some(selection) = &self.text_selection else {
            return;
        };
        let pressed = self.pointer_root(point);
        let over = pressed.is_some_and(|root| {
            self.is_popover(root) && !self.is_dialog(root) && self.root_of(selection.scope) != root
        });
        if !over {
            self.clear_text_selection();
        }
    }

    /// Selects nothing any more unless `point` is on what is selected.
    pub(crate) fn text_leave_outside(&mut self, point: Point) {
        let Some(selection) = &self.text_selection else {
            return;
        };
        let on_it = selection.order.iter().any(|&index| {
            let lines = self.node(index).lines();
            let point = self.point_at(index, point);
            let boxes = lines.zip(selection.range_in(index));
            boxes.is_some_and(|((lines, origin), range)| {
                let mut boxes = lines.selection(range).into_iter();
                boxes.any(|rect| rect.moved(origin).contains(point))
            })
        });
        if !on_it {
            self.clear_text_selection();
        }
    }

    /// Of which texts an action that came to `path` selects all: those of the item something is
    /// selected in or the item on the path, else all of the popover or the window.
    fn all_texts(&self, path: &[usize]) -> Option<(usize, Vec<usize>)> {
        let popover = path.iter().rfind(|&&i| self.is_popover(i)).copied();
        let root = popover.or_else(|| self.modal()).or(self.root)?;
        let selected = self.text_selection.as_ref().map(|s| s.scope);
        let selected = selected.filter(|&scope| self.root_of(scope) == root);
        let on_path = path.last().map(|&index| self.text_scope(index));
        let scopes = [selected, on_path, Some(root)];
        scopes.into_iter().flatten().find_map(|scope| {
            let texts = self.selectable_texts(scope);
            (!texts.is_empty()).then_some((scope, texts))
        })
    }

    pub(crate) fn can_select_text(&self, path: &[usize]) -> bool {
        self.all_texts(path).is_some()
    }

    /// Returns whether there is text to select.
    pub(crate) fn select_all_text(&mut self, path: &[usize]) -> bool {
        let Some((scope, texts)) = self.all_texts(path) else {
            return false;
        };
        let (first, last) = (texts[0], texts[texts.len() - 1]);
        let end = self.text_of(last).map_or(0, str::len);
        let anchor = Place { node: first, at: 0 };
        self.set_text_selection(
            scope,
            anchor,
            Place {
                node: last,
                at: end,
            },
        );
        true
    }

    /// What is selected outside of fields: texts beside each other with tabs between, and those
    /// below others on lines of their own.
    pub(crate) fn copied_text(&self) -> String {
        let Some(selection) = &self.text_selection else {
            return String::new();
        };
        let mut copied = String::new();
        let mut before: Option<Rect> = None;
        for &index in &selection.order {
            let Some(text) = self.text_of(index) else {
                continue;
            };
            let range = selection.ranges[&index].clone();
            // Only touched by an end.
            if range.is_empty() && !text.is_empty() {
                continue;
            }
            let frame = self.text_box(index);
            if let Some(before) = before.replace(frame) {
                let bottom = (before.y + before.height).min(frame.y + frame.height);
                let shared = bottom - before.y.max(frame.y);
                let beside = shared > before.height.min(frame.height) / 2.0;
                copied.push(if beside { '\t' } else { '\n' });
            }
            copied.push_str(&text[range]);
        }
        copied
    }

    /// What is selected, in the field with the focus or else outside of fields.
    #[cfg(feature = "automation")]
    pub(crate) fn selected_text(&self) -> String {
        match self.focused_field().and_then(|index| self.field(index)) {
            Some(field) => field.edit.selected_text().into(),
            None => self.copied_text(),
        }
    }
}
