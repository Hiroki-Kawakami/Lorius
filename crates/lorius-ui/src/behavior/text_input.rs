/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! One-line text fields: edits from the system's text input, the keymap and the pointer.

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::{Point, Rect, Size};

use crate::behavior::text_edit::{EditCommand, Motion, TextEdit};
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{
    Built, Common, Element, EventHandler, Interaction, Kind, Widget, empty, impl_widget,
};
use crate::core::geometry::{Insets, RectExt};
use crate::core::keymap::{Cancel, Confirm, Copy, Cut, Paste, Redo, SelectAll, Undo};
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::style::Look;
use crate::core::tree::{NodeKind, Tree};
use crate::platform::{Platform, TextEvent, TextState};
use crate::text::ShapedText;

/// How long the caret shows, then hides, while it blinks.
const CARET_BLINK: Duration = Duration::from_millis(530);

pub(crate) type ChangeHandler = Rc<dyn Fn(&str, &mut EventCx)>;

#[derive(Default)]
pub(crate) struct FieldSpec {
    value: String,
    placeholder: String,
    on_change: Option<ChangeHandler>,
    on_submit: Option<EventHandler>,
    on_cancel: Option<EventHandler>,
    leading: Option<Element>,
    trailing: Option<Element>,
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

pub struct TextInput {
    common: Common,
    look: Look,
    interaction: Interaction,
    spec: FieldSpec,
}

impl_widget!(TextInput);

/// A one-line text field showing `value`, which the view keeps:
/// [`on_change`](TextInput::on_change) tells each edit, and the view gives the new text back.
/// Its context in the keymap is `TextInput`. It is as high as a line of its text style.
pub fn text_input(value: impl Into<String>) -> Box<TextInput> {
    Box::new(TextInput {
        common: Common {
            role: Some("text-input".into()),
            ..Common::default()
        },
        look: Look::default(),
        interaction: Interaction::default(),
        spec: FieldSpec {
            value: value.into(),
            ..FieldSpec::default()
        },
    })
}

impl TextInput {
    /// Shown while the field is empty.
    pub fn placeholder(mut self: Box<Self>, text: impl Into<String>) -> Box<Self> {
        self.spec.placeholder = text.into();
        self
    }

    /// Shows `element` before the text, a [`gap`](crate::ElementExt::gap) away. A press on it
    /// goes to the field unless it takes presses itself.
    pub fn leading(mut self: Box<Self>, element: Element) -> Box<Self> {
        self.spec.leading = Some(element);
        self
    }

    /// Shows `element` at the end of the field, as [`leading`](Self::leading) does before the
    /// text.
    pub fn trailing(mut self: Box<Self>, element: Element) -> Box<Self> {
        self.spec.trailing = Some(element);
        self
    }

    /// Runs with the whole text after each edit by the user, but not while an input method
    /// composes.
    pub fn on_change(
        mut self: Box<Self>,
        handler: impl Fn(&str, &mut EventCx) + 'static,
    ) -> Box<Self> {
        self.spec.on_change = Some(Rc::new(handler));
        self
    }

    /// Runs on Enter. Without it, Enter goes to what is around the field.
    pub fn on_submit(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.spec.on_submit = Some(Rc::new(handler));
        self
    }

    /// Runs on Escape. Without it, Escape goes to what is around the field.
    pub fn on_cancel(mut self: Box<Self>, handler: impl Fn(&mut EventCx) + 'static) -> Box<Self> {
        self.spec.on_cancel = Some(Rc::new(handler));
        self
    }
}

impl Widget for TextInput {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, _: &mut ViewCx) -> Built {
        Built::spec(Kind::TextInput(self.spec), self.look, self.interaction)
    }
}

/// A field as the tree keeps it.
pub(crate) struct Field {
    pub(crate) edit: TextEdit,
    pub(crate) placeholder: String,
    on_change: Option<ChangeHandler>,
    on_submit: Option<EventHandler>,
    on_cancel: Option<EventHandler>,
    /// As of the last layout.
    pub(crate) shaped: Option<Rc<ShapedText>>,
    pub(crate) placeholder_shaped: Option<Rc<ShapedText>>,
    /// How far the text is moved left to keep the caret in view.
    pub(crate) scroll: f32,
}

impl Field {
    pub(crate) fn new(spec: FieldSpec) -> Self {
        Self {
            edit: TextEdit::new(&spec.value),
            placeholder: spec.placeholder,
            on_change: spec.on_change,
            on_submit: spec.on_submit,
            on_cancel: spec.on_cancel,
            shaped: None,
            placeholder_shaped: None,
            scroll: 0.0,
        }
    }

    /// Takes what a new view says. Returns whether layout changes.
    pub(crate) fn update(&mut self, new: Self, restyled: bool) -> bool {
        // What an input method composes is not told to the view, so the view cannot give it back.
        let value = self.edit.text() != new.edit.text() && self.edit.marked().is_none();
        if value {
            self.edit.replace_all(new.edit.text());
        }
        if value || restyled {
            self.shaped = None;
        }
        let placeholder = self.placeholder != new.placeholder;
        if placeholder || restyled {
            self.placeholder_shaped = None;
        }
        self.placeholder = new.placeholder;
        self.on_change = new.on_change;
        self.on_submit = new.on_submit;
        self.on_cancel = new.on_cancel;
        value || placeholder || restyled
    }
}

impl Pass<'_> {
    fn shape_field(&mut self, index: usize) -> (Rc<ShapedText>, Rc<ShapedText>) {
        let node = self.tree.node_mut(index);
        let style = node.text_style;
        let NodeKind::TextInput(field) = &mut node.kind else {
            unreachable!("text field");
        };
        let text = field
            .shaped
            .get_or_insert_with(|| Rc::new(self.shaper.shape(field.edit.text(), &style)));
        let placeholder = field
            .placeholder_shaped
            .get_or_insert_with(|| Rc::new(self.shaper.shape(&field.placeholder, &style)));
        (Rc::clone(text), Rc::clone(placeholder))
    }

    /// What is before and after the text, with the room each takes along with its gap.
    fn field_sides(&mut self, index: usize) -> Vec<(usize, Size, f32)> {
        let node = self.tree.node(index);
        let (sides, gap) = (node.children.clone(), node.layout.gap.unwrap_or(0.0));
        let offer = Offer {
            width: None,
            height: None,
        };
        let sized = sides.into_iter().map(|side| {
            let size = self.measure(side, offer, Reach::default());
            let room = if size.width > 0.0 {
                size.width + gap
            } else {
                0.0
            };
            (side, size, room)
        });
        sized.collect()
    }

    pub(crate) fn measure_field(&mut self, index: usize) -> Size {
        let (text, placeholder) = self.shape_field(index);
        let mut size = Size {
            // With room for the caret at the end.
            width: text.width.max(placeholder.width) + 1.0,
            height: self.tree.node(index).text_style.line_height,
        };
        for (_, side, room) in self.field_sides(index) {
            size.width += room;
            size.height = size.height.max(side.height);
        }
        size
    }

    /// Places what is beside the text, and makes that room part of the field's padding.
    pub(crate) fn place_field(&mut self, index: usize, content: Rect) {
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
        self.scroll_field(index, content.width - taken.horizontal());
    }

    /// Moves the field's text along as little as keeps its caret inside `width`.
    fn scroll_field(&mut self, index: usize, width: f32) {
        let (text, _) = self.shape_field(index);
        if let NodeKind::TextInput(field) = &mut self.tree.node_mut(index).kind {
            let caret = text.caret_x(field.edit.caret());
            let room = (width - 1.0).max(0.0);
            field.scroll = field
                .scroll
                .max(caret - room)
                .min(caret)
                .min(text.width - room)
                .max(0.0);
        }
    }
}

impl Tree {
    pub(crate) fn is_field(&self, index: usize) -> bool {
        self.is_live(index) && matches!(self.node(index).kind, NodeKind::TextInput(_))
    }

    pub(crate) fn field(&self, index: usize) -> Option<&Field> {
        match &self.node(index).kind {
            NodeKind::TextInput(field) => Some(field),
            _ => None,
        }
    }

    pub(crate) fn focused_field(&self) -> Option<usize> {
        self.focus.filter(|&f| self.is_field(f))
    }

    /// Applies `change` to the field's text, and tells its owner when the text changed.
    fn edit_field(&mut self, index: usize, cx: &mut EventCx, change: impl FnOnce(&mut TextEdit)) {
        self.caret_since = self.now;
        self.layout_dirty = true;
        let NodeKind::TextInput(field) = &mut self.node_mut(index).kind else {
            return;
        };
        let before = field.edit.text().to_owned();
        let composing_before = field.edit.marked().is_some();
        change(&mut field.edit);
        let changed = field.edit.text() != before;
        if changed {
            field.shaped = None;
        }
        let told = (changed || composing_before) && field.edit.marked().is_none();
        if told && let Some(handler) = field.on_change.clone() {
            let text = field.edit.text().to_owned();
            handler(&text, cx);
        }
    }

    pub(crate) fn text_event(&mut self, event: TextEvent, cx: &mut EventCx) {
        let Some(field) = self.focused_field() else {
            return;
        };
        match event {
            TextEvent::Insert(text) => {
                self.edit_field(field, cx, |edit| edit.insert(&one_line(&text)));
            }
            TextEvent::SetMarked { text, selected } => {
                self.edit_field(field, cx, |edit| edit.set_marked(&text, selected));
            }
            TextEvent::Replace {
                range,
                text,
                selected,
            } => self.edit_field(field, cx, |edit| {
                edit.pick(range);
                match selected {
                    Some(selected) => edit.set_marked(&text, selected),
                    None => edit.insert(&one_line(&text)),
                }
            }),
            TextEvent::Select(range) => self.edit_field(field, cx, |edit| edit.pick(range)),
            TextEvent::Unmark => self.edit_field(field, cx, TextEdit::unmark),
            TextEvent::Command(command) => match command {
                EditCommand::Move { motion, extend } => {
                    self.edit_field(field, cx, |edit| edit.move_caret(motion, extend));
                }
                EditCommand::Delete(motion) => {
                    self.edit_field(field, cx, |edit| edit.delete(motion));
                }
                EditCommand::SelectAll => self.edit_field(field, cx, TextEdit::select_all),
                EditCommand::Submit => {
                    self.field_action(field, &Confirm, cx);
                }
                EditCommand::Cancel => {
                    self.field_action(field, &Cancel, cx);
                }
                EditCommand::Tab { backward } => self.step_focus(!backward),
            },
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
                    self.edit_field(index, cx, |edit| edit.delete(Motion::Left));
                }
            }
        } else if action.is::<Paste>() {
            self.requests.paste.set(true);
        } else if action.is::<SelectAll>() {
            self.edit_field(index, cx, TextEdit::select_all);
        } else if action.is::<Undo>() {
            self.edit_field(index, cx, TextEdit::undo);
        } else if action.is::<Redo>() {
            self.edit_field(index, cx, TextEdit::redo);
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

    /// Does what fields asked of the clipboard.
    pub(crate) fn exchange_clipboard(&mut self, platform: &dyn Platform, cx: &mut EventCx) {
        if let Some(text) = self.requests.copied.take() {
            platform.write_clipboard(&text);
        }
        if self.requests.paste.take()
            && let Some(field) = self.focused_field()
            && let Some(text) = platform.read_clipboard()
        {
            self.edit_field(field, cx, |edit| edit.paste(&one_line(&text)));
        }
    }

    /// The offset in the field's text nearest `point`.
    fn field_offset(&self, index: usize, point: Point) -> usize {
        let node = self.node(index);
        let field = self.field(index);
        field.map_or(0, |field| match &field.shaped {
            Some(shaped) => {
                shaped.offset_at(point.x - node.frame.x - node.padding.left + field.scroll)
            }
            None => field.edit.text().len(),
        })
    }

    /// Puts the caret at `point`, or with `extend` moves the selection's end there; a double
    /// press selects the word, a triple all.
    pub(crate) fn field_press(&mut self, index: usize, point: Point, count: u32, extend: bool) {
        let at = self.field_offset(index, point);
        self.edit_field(index, &mut EventCx::default(), |edit| {
            edit.unmark();
            match count {
                0 | 1 => edit.place(at, extend),
                2 => edit.select_word(at),
                _ => edit.select_all(),
            }
        });
    }

    /// Puts the caret at `point`, unless that is on what is selected.
    pub(crate) fn place_outside_selection(&mut self, index: usize, point: Point) {
        let at = self.field_offset(index, point);
        let on_selection = self.field(index).is_some_and(|field| {
            let selection = field.edit.selection();
            !selection.is_empty() && selection.start <= at && at <= selection.end
        });
        if !on_selection {
            self.field_press(index, point, 1, false);
        }
    }

    pub(crate) fn field_drag(&mut self, index: usize, point: Point) {
        let at = self.field_offset(index, point);
        self.edit_field(index, &mut EventCx::default(), |edit| edit.place(at, true));
    }

    /// Has the caret at the start or the end of what is selected in the field.
    pub(crate) fn take_end(&mut self, index: usize, start: bool) {
        self.edit_field(index, &mut EventCx::default(), |edit| edit.take_end(start));
    }

    /// Moves the end of the selection the caret is at to `point`, leaving something selected.
    pub(crate) fn select_to(&mut self, index: usize, point: Point) {
        let at = self.field_offset(index, point);
        self.edit_field(index, &mut EventCx::default(), |edit| edit.select_to(at));
    }

    /// What the system's text input needs to know of the field with the focus.
    pub(crate) fn text_state(&self) -> Option<TextState> {
        let index = self.focused_field()?;
        let node = self.node(index);
        let field = self.field(index)?;
        let view = node.frame.inset(node.padding);
        let marked = field.edit.marked();
        let at = marked.as_ref().map_or(field.edit.caret(), |m| m.start);
        let x = field.shaped.as_ref().map_or(0.0, |s| s.caret_x(at));
        Some(TextState {
            text: field.edit.text().to_owned(),
            selection: field.edit.selection(),
            marked,
            caret: Rect::new(view.x + x - field.scroll, view.y, 1.0, view.height),
        })
    }

    /// Whether the blinking caret shows now.
    pub(crate) fn caret_on(&self) -> bool {
        let since = self.now.saturating_sub(self.caret_since);
        (since.as_millis() / CARET_BLINK.as_millis()).is_multiple_of(2)
    }
}

fn one_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\n', '\r'], " ")
}
