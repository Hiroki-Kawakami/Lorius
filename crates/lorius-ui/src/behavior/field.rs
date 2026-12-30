/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Text fields as the tree keeps them, of one line and of many: how they are laid out, and edits
//! from the system's text input, the keymap and the pointer.

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Point, Rect, Size};

use crate::behavior::edit::{EditCommand, Motion, Sight, TextEdit};
use crate::core::action::{Cancel, Confirm, Copy, Cut, NewLine, Paste, Redo, SelectAll, Undo};
use crate::core::component::EventCx;
use crate::core::element::{Element, EventHandler, empty};
use crate::core::geometry::{Insets, RectExt};
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::scrollbar::runs_past;
use crate::core::style::TextStyle;
use crate::core::transfer::{DataReceived, Outgoing};
use crate::core::tree::{NodeKind, Tree};
use crate::image::decode::Decoders;
use crate::platform::{Platform, TextEvent, TextPlace, TextState};
use crate::text::Shaper;
use crate::text::content::{self, IntoText, SharedText, TextContent};
use crate::text::lines::{Lines, Setting, Spot};

/// How long the caret shows, then hides, while it blinks.
const CARET_BLINK: Duration = Duration::from_millis(530);
/// The room for a caret after the end of a line.
const CARET: f32 = 1.0;
/// How fast text scrolls, in points per second, for each point that the pointer extending a
/// selection is beyond it, and the most.
const PULL: f32 = 12.0;
const PULL_MOST: f32 = 2000.0;

pub(crate) type ChangeHandler = Rc<dyn Fn(&str, &mut EventCx)>;

/// How many lines high a field is, whatever it holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rows {
    pub(crate) min: usize,
    pub(crate) max: Option<usize>,
}

#[derive(Clone, Default)]
pub(crate) struct FieldSpec {
    pub(crate) value: String,
    pub(crate) placeholder: Option<SharedText>,
    /// Of a field of many lines.
    pub(crate) rows: Option<Rows>,
    pub(crate) on_change: Option<ChangeHandler>,
    pub(crate) on_submit: Option<EventHandler>,
    pub(crate) on_cancel: Option<EventHandler>,
    pub(crate) leading: Option<Element>,
    pub(crate) trailing: Option<Element>,
}

impl FieldSpec {
    /// What goes before and after the text, as the field's children: both or neither.
    pub(crate) fn take_sides(&mut self) -> Vec<Element> {
        let sides = [self.leading.take(), self.trailing.take()];
        if sides.iter().all(Option::is_none) {
            return Vec::new();
        }
        sides
            .into_iter()
            .map(|side| side.unwrap_or_else(|| empty()))
            .collect()
    }
}

/// A text laid out for the widths asked for last.
struct Laid<T: ?Sized>(Vec<(Option<f32>, Rc<T>, Rc<Lines>)>);

// Deriving it would ask for a `T` that has a default.
impl<T: ?Sized> Default for Laid<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: ?Sized> Laid<T> {
    /// `lay` may take over what is the same from the lines it gets.
    fn lines(
        &mut self,
        text: &Rc<T>,
        width: Option<f32>,
        lay: impl FnOnce(Option<&Lines>) -> Lines,
    ) -> Rc<Lines> {
        let known = self.0.iter().position(|(known, ..)| *known == width);
        let known = known.map(|at| self.0.remove(at));
        let laid = match known {
            Some(laid) if Rc::ptr_eq(&laid.1, text) => laid,
            before => {
                let lines = lay(before.as_ref().map(|(.., lines)| &**lines));
                (width, Rc::clone(text), Rc::new(lines))
            }
        };
        let lines = Rc::clone(&laid.2);
        self.0.insert(0, laid);
        self.0.truncate(3);
        lines
    }
}

pub(crate) struct Field {
    pub(crate) edit: TextEdit,
    pub(crate) placeholder: SharedText,
    rows: Option<Rows>,
    on_change: Option<ChangeHandler>,
    on_submit: Option<EventHandler>,
    on_cancel: Option<EventHandler>,
    laid: Laid<str>,
    placeholder_laid: Laid<dyn TextContent>,
    /// As of the last layout.
    pub(crate) lines: Option<Rc<Lines>>,
    pub(crate) placeholder_lines: Option<Rc<Lines>>,
    /// How far the text of one line is moved left to keep the caret in view.
    pub(crate) scroll: f32,
}

impl Field {
    pub(crate) fn new(spec: FieldSpec) -> Self {
        Self {
            edit: TextEdit::new(&spec.value),
            placeholder: spec.placeholder.unwrap_or_else(|| "".into_text()),
            rows: spec.rows,
            on_change: spec.on_change,
            on_submit: spec.on_submit,
            on_cancel: spec.on_cancel,
            laid: Laid::default(),
            placeholder_laid: Laid::default(),
            lines: None,
            placeholder_lines: None,
            scroll: 0.0,
        }
    }

    /// Whether it has many lines, and scrolls by itself.
    pub(crate) fn is_area(&self) -> bool {
        self.rows.is_some()
    }

    /// Takes what a new view says. Returns whether layout changes.
    pub(crate) fn update(&mut self, new: Self, restyled: bool) -> bool {
        let value = self.edit.text() != new.edit.text();
        if value {
            self.edit.replace_all(&new.edit.text());
        }
        if restyled {
            self.laid = Laid::default();
            self.placeholder_laid = Laid::default();
        }
        let placeholder = !content::lays_out_as(&self.placeholder, &new.placeholder);
        if !content::same(&self.placeholder, &new.placeholder) {
            self.placeholder = new.placeholder;
        }
        let rows = std::mem::replace(&mut self.rows, new.rows) != new.rows;
        self.on_change = new.on_change;
        self.on_submit = new.on_submit;
        self.on_cancel = new.on_cancel;
        value || placeholder || rows || restyled
    }

    /// `text` with line breaks as the field has them.
    fn typed(&self, text: &str) -> String {
        let line_break = if self.is_area() { "\n" } else { " " };
        text.replace("\r\n", "\n").replace(['\n', '\r'], line_break)
    }

    fn lay(
        &mut self,
        shaper: &mut dyn Shaper,
        style: &TextStyle,
        width: Option<f32>,
    ) -> (Rc<Lines>, Rc<Lines>) {
        let setting = Setting {
            width: width.filter(|_| self.is_area()),
            one_line: !self.is_area(),
            ..Setting::new(style)
        };
        let (text, placeholder) = (self.edit.shown(), &self.placeholder);
        (
            self.laid.lines(text, setting.width, |before| {
                Lines::lay(shaper, text, &setting, before)
            }),
            self.placeholder_laid
                .lines(placeholder, setting.width, |_| {
                    Lines::of(shaper, &**placeholder, &setting)
                }),
        )
    }
}

impl Pass<'_> {
    fn field_lines(&mut self, index: usize, width: Option<f32>) -> (Rc<Lines>, Rc<Lines>) {
        let node = self.tree.node_mut(index);
        let style = node.text_style;
        let NodeKind::Field(field) = &mut node.kind else {
            unreachable!("text field");
        };
        field.lay(self.shaper, &style, width)
    }

    /// What is before and after the text, with the room each takes along with its gap.
    fn field_sides(&mut self, index: usize) -> Vec<(usize, Size, f32)> {
        let node = self.tree.node(index);
        let (sides, gap) = (node.children.clone(), node.layout.gap_x.unwrap_or(0.0));
        let sized = sides.into_iter().map(|side| {
            let size = self.measure(side, Offer::UNLIMITED, Reach::default());
            let room = if size.width > 0.0 {
                size.width + gap
            } else {
                0.0
            };
            (side, size, room)
        });
        sized.collect()
    }

    pub(crate) fn measure_field(&mut self, index: usize, room: Option<f32>) -> Size {
        let within = room.map(|room| (room - CARET).max(0.0));
        let (text, placeholder) = self.field_lines(index, within);
        let node = self.tree.node(index);
        let mut size = Size {
            width: text.width.max(placeholder.width) + CARET,
            height: node.text_style.line_height,
        };
        if let Some(Rows { min, max }) = self.tree.field(index).and_then(|field| field.rows) {
            let height = if text.len() == 0 {
                placeholder.height
            } else {
                text.height
            };
            let most = max.map_or(f32::INFINITY, |max| max.max(min) as f32);
            size.height = height.clamp(min as f32 * size.height, most * size.height);
            let bars = self
                .tree
                .bar_room(index, false, runs_past(height, size.height));
            size.width += bars.horizontal();
            // It takes all the room rather than grow with each word.
            let breaks = text.breaks_lines() || placeholder.breaks_lines();
            if let Some(room) = room.filter(|&room| breaks || size.width > room) {
                size.width = room;
            }
        }
        for (_, side, room) in self.field_sides(index) {
            size.width += room;
            size.height = size.height.max(side.height);
        }
        size
    }

    /// How far below the top of its content, which is of size `content`, the first line of the
    /// field has its baseline.
    pub(crate) fn field_baseline(&mut self, index: usize, content: Size) -> f32 {
        if self.tree.is_area(index) {
            let within = (content.width - CARET).max(0.0);
            self.field_lines(index, Some(within)).0.first_baseline()
        } else {
            let (lines, _) = self.field_lines(index, None);
            (content.height - lines.height) / 2.0 + lines.first_baseline()
        }
    }

    /// Places what is beside the text, and makes that room part of the field's padding.
    pub(crate) fn place_field(&mut self, index: usize, content: Rect) {
        if self.tree.is_area(index) {
            self.place_area(index);
            return;
        }
        let sides = self.field_sides(index);
        let mut taken = Insets::ZERO;
        for (at, (side, size, room)) in sides.into_iter().enumerate() {
            let x = if at == 0 {
                taken.left = room;
                content.x
            } else {
                taken.right = room;
                content.x + content.width - size.width
            };
            let y = content.y + (content.height - size.height) / 2.0;
            let frame = Rect::new(x, y, size.width, size.height);
            self.place(side, frame, Reach::default());
        }
        let node = self.tree.node_mut(index);
        node.padding = node.padding.zip(taken, |padding, side| padding + side);
        self.show_field(index, None);
        self.scroll_field(index, content.width - taken.horizontal());
    }

    pub(crate) fn place_area(&mut self, index: usize) {
        let frame = self.tree.node(index).frame;
        let content = loop {
            let padding = self.tree.node(index).padding;
            let room = (frame.width - padding.horizontal() - CARET).max(0.0);
            let height = self.show_field(index, Some(room));
            let content = Size {
                width: frame.width,
                height: height + padding.vertical(),
            };
            if !self.tree.make_bar_room(index, content) {
                break content;
            }
        };
        self.settle_scroll(index, content, frame);
    }

    /// Has the field show its text in lines for `width`. Returns how high they are.
    fn show_field(&mut self, index: usize, width: Option<f32>) -> f32 {
        let (text, placeholder) = self.field_lines(index, width);
        let height = text.height;
        if let NodeKind::Field(field) = &mut self.tree.node_mut(index).kind {
            field.lines = Some(text);
            field.placeholder_lines = Some(placeholder);
        }
        height
    }

    /// Moves the field's text along as little as keeps its caret inside `width`.
    fn scroll_field(&mut self, index: usize, width: f32) {
        if let NodeKind::Field(field) = &mut self.tree.node_mut(index).kind
            && let Some(lines) = &field.lines
        {
            let caret = lines.x_of(field.edit.caret());
            let room = (width - CARET).max(0.0);
            field.scroll = field
                .scroll
                .max(caret - room)
                .min(caret)
                .min(lines.width - room)
                .max(0.0);
        }
    }
}

impl Tree {
    pub(crate) fn is_field(&self, index: usize) -> bool {
        self.is_live(index) && matches!(self.node(index).kind, NodeKind::Field(_))
    }

    pub(crate) fn field(&self, index: usize) -> Option<&Field> {
        match &self.node(index).kind {
            NodeKind::Field(field) => Some(field),
            _ => None,
        }
    }

    /// Whether node `index` is a field of many lines.
    pub(crate) fn is_area(&self, index: usize) -> bool {
        self.is_live(index) && self.field(index).is_some_and(Field::is_area)
    }

    pub(crate) fn focused_field(&self) -> Option<usize> {
        self.focus.filter(|&f| self.is_field(f))
    }

    /// Applies `change` to the field's text, and tells its owner when the text changed.
    fn edit_field(&mut self, index: usize, cx: &mut EventCx, change: impl FnOnce(&mut TextEdit)) {
        self.caret_since = self.now;
        self.layout_dirty = true;
        self.reveal_caret |= self.is_area(index);
        let NodeKind::Field(field) = &mut self.node_mut(index).kind else {
            return;
        };
        let before = field.edit.revision();
        change(&mut field.edit);
        if field.edit.revision() != before
            && let Some(handler) = field.on_change.clone()
        {
            let text = field.edit.text().into_owned();
            handler(&text, cx);
        }
    }

    /// Keeps what an input method composes in node `index`, if that is a field, as it loses the
    /// focus.
    pub(crate) fn settle_field(&mut self, index: usize) {
        if self.field(index).is_some_and(|f| f.edit.marked().is_some()) {
            let mut cx = self.event_cx(Some(index));
            self.edit_field(index, &mut cx, TextEdit::settle);
            self.ask_later(cx);
        }
    }

    /// Runs `change` with the lines of the field as the caret moves in them.
    fn edit_in_lines(
        &mut self,
        index: usize,
        cx: &mut EventCx,
        change: impl FnOnce(&mut TextEdit, Option<Sight>),
    ) {
        let node = self.node(index);
        let lines = self.field(index).and_then(|field| field.lines.clone());
        let room = node.frame.height - node.padding.vertical();
        let page = (room / node.text_style.line_height) as usize;
        self.edit_field(index, cx, |edit| {
            let sight = lines.as_deref().map(|lines| Sight {
                lines,
                page: page.saturating_sub(1),
            });
            change(edit, sight);
        });
    }

    pub(crate) fn text_event(&mut self, event: TextEvent, cx: &mut EventCx) {
        let Some(index) = self.focused_field() else {
            return;
        };
        let typed = |text: &str| {
            let field = self.field(index);
            field.map_or_else(String::new, |field| field.typed(text))
        };
        match event {
            TextEvent::Insert(text) => {
                let text = typed(&text);
                self.edit_field(index, cx, |edit| edit.insert(&text));
            }
            TextEvent::SetMarked { text, selected } => {
                self.edit_field(index, cx, |edit| edit.compose(&text, selected));
            }
            TextEvent::Replace {
                range,
                text,
                selected,
            } => {
                let text = if selected.is_some() {
                    text
                } else {
                    typed(&text)
                };
                self.edit_field(index, cx, |edit| edit.replace(range, &text, selected));
            }
            TextEvent::Select(range) => self.edit_field(index, cx, |edit| edit.pick(range)),
            TextEvent::Unmark => self.edit_field(index, cx, TextEdit::settle),
            TextEvent::Command(command) => match command {
                EditCommand::Move { motion, extend } => {
                    self.edit_in_lines(index, cx, |edit, sight| {
                        edit.move_caret(motion, extend, sight);
                    });
                }
                EditCommand::Delete(motion) => {
                    self.edit_in_lines(index, cx, |edit, sight| edit.delete(motion, sight));
                }
                EditCommand::SelectAll => self.edit_field(index, cx, TextEdit::select_all),
                EditCommand::Enter => {
                    if !self.field_action(index, &NewLine, cx) {
                        self.field_action(index, &Confirm, cx);
                    }
                }
                EditCommand::Cancel => {
                    self.field_action(index, &Cancel, cx);
                }
                EditCommand::Tab { backward } => self.step_focus(!backward),
            },
        }
    }

    /// Whether [`field_action`](Self::field_action) would change or tell anything, or `None`
    /// where node `index` is no field or `action` means nothing for it.
    pub(crate) fn field_can(&self, index: usize, action: &dyn Any) -> Option<bool> {
        let field = self.field(index)?;
        let edit = &field.edit;
        if action.is::<Copy>() || action.is::<Cut>() {
            Some(!edit.selection().is_empty())
        } else if action.is::<Paste>() {
            Some(true)
        } else if action.is::<SelectAll>() {
            Some(!edit.shown().is_empty())
        } else if action.is::<Undo>() {
            Some(edit.can_undo())
        } else if action.is::<Redo>() {
            Some(edit.can_redo())
        } else if action.is::<NewLine>() {
            field.is_area().then_some(true)
        } else if action.is::<Confirm>() {
            field.on_submit.as_ref().map(|_| true)
        } else if action.is::<Cancel>() {
            field.on_cancel.as_ref().map(|_| true)
        } else {
            None
        }
    }

    /// Does what `action` means for a field. Returns whether it means anything.
    pub(crate) fn field_action(
        &mut self,
        index: usize,
        action: &dyn Any,
        cx: &mut EventCx,
    ) -> bool {
        let Some(field) = self.field(index) else {
            return false;
        };
        if action.is::<Copy>() || action.is::<Cut>() {
            let selected = field.edit.selected_text().to_owned();
            if !selected.is_empty() {
                *self.requests.copied.borrow_mut() = Some(selected);
                if action.is::<Cut>() {
                    self.edit_field(index, cx, |edit| edit.delete(Motion::Left, None));
                }
            }
        } else if action.is::<Paste>() {
            return self.ask_to_paste(&self.path_to(index));
        } else if action.is::<SelectAll>() {
            self.edit_field(index, cx, TextEdit::select_all);
        } else if action.is::<Undo>() {
            self.edit_field(index, cx, TextEdit::undo);
        } else if action.is::<Redo>() {
            self.edit_field(index, cx, TextEdit::redo);
        } else if action.is::<NewLine>() && field.is_area() {
            self.edit_field(index, cx, |edit| edit.insert("\n"));
        } else {
            let handler = if action.is::<Confirm>() {
                field.on_submit.clone()
            } else if action.is::<Cancel>() {
                field.on_cancel.clone()
            } else {
                None
            };
            let Some(handler) = handler else {
                return false;
            };
            handler(cx);
        }
        true
    }

    /// Does what was asked of the clipboard.
    pub(crate) fn exchange_clipboard(&mut self, platform: &dyn Platform, cx: &mut EventCx) {
        if let Some(text) = self.requests.copied.take() {
            platform.write_clipboard(Outgoing {
                offer: text.into(),
                decoders: Decoders::default(),
            });
        }
        if let Some(path) = self.requests.paste.take() {
            self.paste(&path, &DataReceived::on_board(&platform.clipboard()), cx);
        }
    }

    pub(crate) fn paste_text(&mut self, index: usize, text: &str, cx: &mut EventCx) {
        if let Some(text) = self.field(index).map(|field| field.typed(text)) {
            self.edit_field(index, cx, |edit| edit.paste(&text));
        }
    }

    /// The place for a caret in the field's text nearest `point`.
    fn field_spot(&self, index: usize, point: Point) -> Spot {
        let end = || {
            Spot::at(
                self.field(index)
                    .map_or(0, |field| field.edit.shown().len()),
            )
        };
        let point = self.point_at(index, point);
        self.node(index)
            .lines()
            .map_or_else(end, |(lines, origin)| {
                lines.spot_at(Point {
                    x: point.x - origin.x,
                    y: point.y - origin.y,
                })
            })
    }

    /// Puts the caret at `point`, or with `extend` moves the selection's end there; a double
    /// press selects the word, a triple the paragraph.
    pub(crate) fn field_press(&mut self, index: usize, point: Point, count: u32, extend: bool) {
        let spot = self.field_spot(index, point);
        let mut cx = self.event_cx(Some(index));
        self.edit_field(index, &mut cx, |edit| match count {
            0 | 1 => edit.place(spot, extend),
            2 => edit.select_word(spot.at),
            _ => edit.select_paragraph(spot.at),
        });
    }

    /// Puts the caret at `point`, unless that is on what is selected.
    pub(crate) fn place_outside_selection(&mut self, index: usize, point: Point) {
        let at = self.field_spot(index, point).at;
        let on_selection = self.field(index).is_some_and(|field| {
            let selection = field.edit.selection();
            !selection.is_empty() && selection.start <= at && at <= selection.end
        });
        if !on_selection {
            self.field_press(index, point, 1, false);
        }
    }

    /// Whether node `index` is a field or a text, which the pointer selects in.
    pub(crate) fn holds_text(&self, index: usize) -> bool {
        self.is_field(index) || (self.is_live(index) && self.text_of(index).is_some())
    }

    /// Moves the end of the selection that started in field or text `index` to `point`.
    pub(crate) fn drag_selection(&mut self, index: usize, point: Point) {
        let near = self.near_shown(index, point);
        if self.is_field(index) {
            self.extend_to(index, near, |edit, spot| edit.place(spot, true));
        } else {
            self.text_extend(near, false);
        }
    }

    /// Has the start or the end of what is selected in field or text `index` be the end that
    /// moves.
    pub(crate) fn take_end(&mut self, index: usize, start: bool) {
        if self.is_field(index) {
            let mut cx = self.event_cx(Some(index));
            self.edit_field(index, &mut cx, |edit| edit.take_end(start));
        } else {
            self.text_take_end(start);
        }
    }

    /// As [`drag_selection`](Self::drag_selection), leaving something selected.
    pub(crate) fn select_to(&mut self, index: usize, point: Point) {
        let near = self.near_shown(index, point);
        if self.is_field(index) {
            self.extend_to(index, near, TextEdit::select_to);
        } else {
            self.text_extend(near, true);
        }
    }

    fn extend_to(&mut self, index: usize, point: Point, change: impl FnOnce(&mut TextEdit, Spot)) {
        let spot = self.field_spot(index, point);
        let reveal = self.reveal_caret;
        let mut cx = self.event_cx(Some(index));
        self.edit_field(index, &mut cx, |edit| change(edit, spot));
        self.reveal_caret = reveal;
    }

    /// `point`, or the nearest to it where the text around it shows: that scrolls there with
    /// time rather than at once.
    fn near_shown(&mut self, index: usize, point: Point) -> Point {
        self.selecting = Some((index, point, self.now));
        match self.shown_lines(index) {
            Some((scroller, top, bottom)) => {
                let at = self.point_at(scroller, point);
                self.mapping_of(scroller).point(Point {
                    y: at.y.min(bottom - 1.0).max(top),
                    ..at
                })
            }
            None => point,
        }
    }

    /// The innermost scroller that shows what is selected in at `index`, a field of many lines
    /// itself or what is around a text, and from where to where it does, as its frame is.
    fn shown_lines(&self, index: usize) -> Option<(usize, f32, f32)> {
        if self.is_field(index) && !self.is_area(index) {
            return None;
        }
        let mut path = self.path_to(index).into_iter();
        let scroller = path.rfind(|&at| self.node(at).scrolls())?;
        let node = self.node(scroller);
        let view = node.frame.inset(node.padding);
        let shown = self.shown_part(scroller).intersection(view);
        Some((scroller, shown.y, shown.y + shown.height))
    }

    /// Scrolls what the pointer selects in while that is above or below what shows. Returns the
    /// field or text and the pointer if something else is under that now.
    pub(crate) fn scroll_selecting(&mut self) -> Option<(usize, Point)> {
        let (index, point, then) = self.selecting?;
        let now = self.now;
        self.selecting = Some((index, point, now));
        let (scroller, top, bottom) = self.shown_lines(index)?;
        let at = self.point_at(scroller, point);
        let beyond = (top - at.y).max(0.0) - (at.y - bottom).max(0.0);
        let time = now.saturating_sub(then).as_secs_f32().min(0.1);
        let by = Point {
            x: 0.0,
            y: (beyond * PULL).clamp(-PULL_MOST, PULL_MOST) * time,
        };
        if by.y == 0.0 {
            return None;
        }
        let by = self.mapping_of(scroller).way(by);
        let scroller = self.scroller_along(index, by)?;
        self.scroll_along_with(scroller, by)
            .then_some((index, point))
    }

    /// The caret of a field with the height of its line, or for one of one line that of the
    /// field.
    pub(crate) fn caret_box(&self, index: usize, spot: Spot) -> Rect {
        let node = self.node(index);
        let view = node.frame.inset(node.padding);
        let Some((lines, origin)) = node.lines() else {
            return Rect { width: 1.0, ..view };
        };
        let x = origin.x + lines.x_of(spot);
        if !self.is_area(index) {
            return Rect::new(x, view.y, 1.0, view.height);
        }
        let (top, height) = lines.span(spot);
        Rect::new(x, origin.y + top, 1.0, height)
    }

    /// What the system's text input needs to know of the field with the focus.
    pub(crate) fn text_state(&self) -> Option<TextState> {
        let index = self.focused_field()?;
        let edit = &self.field(index)?.edit;
        let marked = edit.marked();
        let at = marked.as_ref().map_or(edit.caret(), |m| Spot::at(m.start));
        let node = self.node(index);
        let shown = self.shown_part(index);
        let shown = shown.intersection(node.frame.inset(node.padding));
        let mapping = self.mapping_of(index);
        let place = node.lines().map(|(lines, origin)| TextPlace {
            lines: Rc::clone(lines),
            origin,
            mapping,
            shown: mapping.rect(shown),
        });
        Some(TextState {
            text: Rc::clone(edit.shown()),
            selection: edit.selection(),
            marked,
            caret: mapping.rect(self.caret_box(index, at)),
            place,
        })
    }

    /// Whether the blinking caret shows now.
    pub(crate) fn caret_on(&self) -> bool {
        let since = self.now.saturating_sub(self.caret_since);
        (since.as_millis() / CARET_BLINK.as_millis()).is_multiple_of(2)
    }
}
