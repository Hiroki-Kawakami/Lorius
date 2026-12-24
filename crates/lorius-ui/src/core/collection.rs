/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Lists and grids of many items, of which only those in view are built.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use lorius_gfx::{Rect, Size};

use crate::core::component::ViewCx;
use crate::core::element::{
    Built, Common, Element, Interaction, IntoElement, Kind, Widget, hash_of, impl_widget,
};
use crate::core::geometry::RectExt;
use crate::core::layout::Pass;
use crate::core::safe_area::Reach;
use crate::core::state::ComponentId;
use crate::core::style::{Direction, Look};
use crate::core::tree::NodeKind;

/// A way an arrow key moves the focus among items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toward {
    Left,
    Right,
    Up,
    Down,
}

/// Places the items of a [`collection`]: works out every item's frame within the content, and
/// tells which lie in a rect.
pub trait CollectionLayout: 'static {
    /// Works the frames out for `count` items shown in `viewport`, and returns the size of the
    /// content, which scrolls where it is larger.
    fn prepare(&mut self, viewport: Size, count: usize) -> Size;

    /// The items whose frames meet `rect`, with their frames.
    fn items_in(&self, rect: Rect) -> Vec<(usize, Rect)>;

    fn frame_of(&self, index: usize) -> Option<Rect>;

    /// The item an arrow key moves the focus to from `index`. By default the nearest item wholly
    /// past `index` that way, those beside it first.
    fn neighbor(&self, index: usize, toward: Toward) -> Option<usize> {
        const FAR: f32 = 1.0e7;
        let from = self.frame_of(index)?;
        let beyond = match toward {
            Toward::Left => Rect::new(from.x - FAR, -FAR, FAR, 2.0 * FAR),
            Toward::Right => Rect::new(from.x + from.width, -FAR, FAR, 2.0 * FAR),
            Toward::Up => Rect::new(-FAR, from.y - FAR, 2.0 * FAR, FAR),
            Toward::Down => Rect::new(-FAR, from.y + from.height, 2.0 * FAR, FAR),
        };
        let distance = |frame: Rect| {
            let (a, b) = (from.center(), frame.center());
            let (dx, dy) = ((a.x - b.x).abs(), (a.y - b.y).abs());
            match toward {
                Toward::Left | Toward::Right => {
                    let beside = frame.y < from.y + from.height && from.y < frame.y + frame.height;
                    (!beside, dx, dy)
                }
                Toward::Up | Toward::Down => {
                    let beside = frame.x < from.x + from.width && from.x < frame.x + frame.width;
                    (!beside, dy, dx)
                }
            }
        };
        self.items_in(beyond)
            .into_iter()
            .filter(|&(i, _)| i != index)
            .map(|(i, frame)| (i, distance(frame)))
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(Ordering::Equal))
            .map(|(i, _)| i)
    }
}

fn meets(a: Rect, b: Rect) -> bool {
    !a.intersection(b).is_empty()
}

/// Items of one length in a line.
pub struct ListLayout {
    direction: Direction,
    length: f32,
    gap: f32,
    viewport: Size,
    count: usize,
}

impl ListLayout {
    fn along(direction: Direction, length: f32) -> Self {
        Self {
            direction,
            length,
            gap: 0.0,
            viewport: Size::default(),
            count: 0,
        }
    }

    /// Items `height` high one above another, as wide as the viewport.
    pub fn rows(height: f32) -> Self {
        Self::along(Direction::Column, height)
    }

    /// Items `width` wide side by side, as high as the viewport.
    pub fn columns(width: f32) -> Self {
        Self::along(Direction::Row, width)
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    fn step(&self) -> f32 {
        (self.length + self.gap).max(f32::EPSILON)
    }
}

impl CollectionLayout for ListLayout {
    fn prepare(&mut self, viewport: Size, count: usize) -> Size {
        self.viewport = viewport;
        self.count = count;
        let length = (count as f32 * self.step() - self.gap).max(0.0);
        match self.direction {
            Direction::Column => Size {
                width: viewport.width,
                height: length,
            },
            Direction::Row => Size {
                width: length,
                height: viewport.height,
            },
        }
    }

    fn items_in(&self, rect: Rect) -> Vec<(usize, Rect)> {
        let (from, to) = match self.direction {
            Direction::Column => (rect.y, rect.y + rect.height),
            Direction::Row => (rect.x, rect.x + rect.width),
        };
        let first = (from / self.step()).floor().max(0.0) as usize;
        let last = ((to / self.step()).ceil().max(0.0) as usize).min(self.count);
        (first..last)
            .filter_map(|i| self.frame_of(i).map(|frame| (i, frame)))
            .filter(|(_, frame)| meets(*frame, rect))
            .collect()
    }

    fn frame_of(&self, index: usize) -> Option<Rect> {
        let at = index as f32 * self.step();
        (index < self.count).then(|| match self.direction {
            Direction::Column => Rect::new(0.0, at, self.viewport.width, self.length),
            Direction::Row => Rect::new(at, 0.0, self.length, self.viewport.height),
        })
    }

    fn neighbor(&self, index: usize, toward: Toward) -> Option<usize> {
        let next = match (self.direction, toward) {
            (Direction::Column, Toward::Down) | (Direction::Row, Toward::Right) => index + 1,
            (Direction::Column, Toward::Up) | (Direction::Row, Toward::Left) => {
                index.checked_sub(1)?
            }
            _ => return None,
        };
        (next < self.count).then_some(next)
    }
}

/// Cells in rows, as many beside each other as leaves each at least a given width.
pub struct GridLayout {
    min_width: f32,
    row_height: Rc<dyn Fn(f32) -> f32>,
    gap: Size,
    columns: usize,
    cell: Size,
    count: usize,
}

impl GridLayout {
    /// Cells at least `min_width` wide sharing the width, each row as high as `row_height` gives
    /// for the width they get.
    pub fn cells(min_width: f32, row_height: impl Fn(f32) -> f32 + 'static) -> Self {
        Self {
            min_width,
            row_height: Rc::new(row_height),
            gap: Size::default(),
            columns: 1,
            cell: Size::default(),
            count: 0,
        }
    }

    pub fn gap(mut self, x: f32, y: f32) -> Self {
        self.gap = Size {
            width: x,
            height: y,
        };
        self
    }
}

impl CollectionLayout for GridLayout {
    fn prepare(&mut self, viewport: Size, count: usize) -> Size {
        let room = viewport.width.max(0.0);
        let columns = (room + self.gap.width) / (self.min_width + self.gap.width).max(1.0);
        self.columns = (columns.floor() as usize).max(1);
        let gaps = self.gap.width * (self.columns - 1) as f32;
        let width = ((room - gaps) / self.columns as f32).max(0.0);
        self.cell = Size {
            width,
            height: (self.row_height)(width).max(1.0),
        };
        self.count = count;
        let rows = count.div_ceil(self.columns) as f32;
        Size {
            width: viewport.width,
            height: (rows * (self.cell.height + self.gap.height) - self.gap.height).max(0.0),
        }
    }

    fn items_in(&self, rect: Rect) -> Vec<(usize, Rect)> {
        let step = self.cell.height + self.gap.height;
        let first = (rect.y / step).floor().max(0.0) as usize;
        let last = ((rect.y + rect.height) / step).ceil().max(0.0) as usize;
        let to = last.saturating_mul(self.columns).min(self.count);
        (first.saturating_mul(self.columns)..to)
            .filter_map(|i| self.frame_of(i).map(|frame| (i, frame)))
            .filter(|(_, frame)| meets(*frame, rect))
            .collect()
    }

    fn frame_of(&self, index: usize) -> Option<Rect> {
        let (row, column) = (index / self.columns, index % self.columns);
        (index < self.count).then(|| {
            Rect::new(
                column as f32 * (self.cell.width + self.gap.width),
                row as f32 * (self.cell.height + self.gap.height),
                self.cell.width,
                self.cell.height,
            )
        })
    }

    /// Down from above a short last row goes to its last cell.
    fn neighbor(&self, index: usize, toward: Toward) -> Option<usize> {
        if index >= self.count {
            return None;
        }
        let (row, column) = (index / self.columns, index % self.columns);
        match toward {
            Toward::Left => (column > 0).then(|| index - 1),
            Toward::Right => {
                (column + 1 < self.columns && index + 1 < self.count).then(|| index + 1)
            }
            Toward::Up => index.checked_sub(self.columns),
            Toward::Down => {
                let last_row = (self.count - 1) / self.columns;
                (row < last_row).then(|| (index + self.columns).min(self.count - 1))
            }
        }
    }
}

pub(crate) type ItemBuilder = Rc<dyn Fn(usize, &mut ViewCx) -> Element>;
pub(crate) type ItemKey = Rc<dyn Fn(usize) -> u64>;

pub(crate) struct CollectionSpec {
    pub(crate) count: usize,
    pub(crate) layout: Box<dyn CollectionLayout>,
    pub(crate) item: ItemBuilder,
    pub(crate) key_of: Option<ItemKey>,
}

pub struct Collection {
    common: Common,
    look: Look,
    interaction: Interaction,
    spec: CollectionSpec,
}

impl_widget!(Collection);

/// `count` items placed by `layout`, scrolling where they run past the box, which takes the
/// room it is given. `item` builds the items in view and a little around it, those that come
/// into view as it scrolls, and all of them again with each view. The arrow keys move the focus
/// among them. Its padding scrolls with the items and keeps clear of the safe area.
pub fn collection<E: IntoElement>(
    count: usize,
    layout: impl CollectionLayout,
    item: impl Fn(usize, &mut ViewCx) -> E + 'static,
) -> Box<Collection> {
    Box::new(Collection {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        spec: CollectionSpec {
            count,
            layout: Box::new(layout),
            item: Rc::new(move |index, cx| item(index, cx).into_element()),
            key_of: None,
        },
    })
}

impl Collection {
    /// What tells the items apart, so that one keeps its state while others come and go before
    /// it. Without it an item is its index.
    pub fn key_of<K: Hash>(mut self: Box<Self>, key: impl Fn(usize) -> K + 'static) -> Box<Self> {
        self.spec.key_of = Some(Rc::new(move |index| hash_of(key(index))));
        self
    }
}

impl Widget for Collection {
    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(self: Box<Self>, _: &mut ViewCx) -> Built {
        Built::spec(Kind::Collection(self.spec), self.look, self.interaction)
    }
}

/// Holds the items built so far as its children.
pub(crate) struct CollectionNode {
    pub(crate) count: usize,
    pub(crate) layout: Box<dyn CollectionLayout>,
    pub(crate) item: ItemBuilder,
    pub(crate) key_of: Option<ItemKey>,
    /// The component whose view placed the collection.
    pub(crate) owner: ComponentId,
    /// By key, the index and node of each item built.
    pub(crate) built: HashMap<u64, (usize, usize)>,
    /// A new view placed it, so all items are to be built again.
    pub(crate) stale: bool,
    /// The item the focus is in, or was in last, by key and index: where Tab comes back to. It
    /// stays built wherever the collection scrolls.
    pub(crate) cursor: Option<(u64, usize)>,
}

impl CollectionNode {
    pub(crate) fn new(spec: CollectionSpec, owner: ComponentId) -> Self {
        Self {
            count: spec.count,
            layout: spec.layout,
            item: spec.item,
            key_of: spec.key_of,
            owner,
            built: HashMap::new(),
            stale: true,
            cursor: None,
        }
    }

    pub(crate) fn key(&self, index: usize) -> u64 {
        self.key_of
            .as_ref()
            .map_or(index as u64, |key_of| key_of(index))
    }

    /// Follows the cursor's item after items came and went, or keeps the index when it is gone.
    fn settle_cursor(&mut self) {
        let Some((key, index)) = self.cursor else {
            return;
        };
        if self.count == 0 {
            self.cursor = None;
        } else if index >= self.count || self.key(index) != key {
            let found = (0..self.count).find(|&i| self.key(i) == key);
            let index = found.unwrap_or(index.min(self.count - 1));
            self.cursor = Some((self.key(index), index));
        }
    }
}

impl Pass<'_> {
    /// Places the items in `view` and half a view around it, building those that are not yet,
    /// and drops the others.
    pub(crate) fn place_collection(&mut self, index: usize, view: Rect) {
        let padding = self.tree.node(index).padding;
        let inner = view.inset(padding).size();
        let node = self.tree.node_mut(index);
        let NodeKind::Collection(collection) = &mut node.kind else {
            return;
        };
        let content = collection.layout.prepare(inner, collection.count);
        collection.settle_cursor();
        self.settle_scroll(
            index,
            Size {
                width: content.width + padding.horizontal(),
                height: content.height + padding.vertical(),
            },
            view,
        );
        let node = self.tree.node_mut(index);
        let offset = node.scroll.offset;
        let text_style = node.text_style;
        let NodeKind::Collection(collection) = &mut node.kind else {
            return;
        };
        let around = Rect::new(
            offset.x - padding.left - view.width / 2.0,
            offset.y - padding.top - view.height / 2.0,
            view.width * 2.0,
            view.height * 2.0,
        );
        let mut wanted: Vec<(u64, usize, Rect)> = collection
            .layout
            .items_in(around)
            .into_iter()
            .map(|(i, frame)| (collection.key(i), i, frame))
            .collect();
        if let Some((key, i)) = collection.cursor
            && collection.built.contains_key(&key)
            && !wanted.iter().any(|(k, _, _)| *k == key)
            && let Some(frame) = collection.layout.frame_of(i)
        {
            wanted.push((key, i, frame));
        }
        wanted.sort_by_key(|(_, i, _)| *i);
        let stale = std::mem::take(&mut collection.stale);
        let mut previous = std::mem::take(&mut collection.built);
        let (item, owner) = (Rc::clone(&collection.item), collection.owner);

        let mut built = HashMap::new();
        let mut children = Vec::with_capacity(wanted.len());
        for (key, i, frame) in wanted {
            let node = match previous.remove(&key) {
                Some((was, node)) if was == i && !stale => node,
                kept => {
                    let mut cx = ViewCx {
                        tree: self.tree,
                        id: owner,
                    };
                    let element = item(i, &mut cx);
                    let kept = kept.map(|(_, node)| node);
                    self.tree.reconcile(element, kept, text_style, owner)
                }
            };
            self.tree.node_mut(node).parent = Some(index);
            built.insert(key, (i, node));
            children.push(node);
            let frame = Rect {
                x: view.x + padding.left + frame.x - offset.x,
                y: view.y + padding.top + frame.y - offset.y,
                ..frame
            };
            self.place(node, frame, Reach::default());
        }
        for (_, node) in previous.into_values() {
            self.tree.remove(node);
        }
        let node = self.tree.node_mut(index);
        node.children = children;
        if let NodeKind::Collection(collection) = &mut node.kind {
            collection.built = built;
        }
    }
}
