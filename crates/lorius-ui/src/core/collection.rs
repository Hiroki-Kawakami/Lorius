/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Lists and grids of many items, of which only those in view are built.

use std::borrow::Borrow;
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;

use lorius_gfx::{Point, Rect, Size};

use crate::behavior::select::{Pick, Selecting, Selection};
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{
    Built, Common, Element, Interact, Interaction, IntoElement, Kind, Paint, Widget, hash_of,
};
use crate::core::geometry::RectExt;
use crate::core::items::KeyedItems;
use crate::core::layout::Pass;
use crate::core::safe_area::Reach;
use crate::core::state::ComponentId;
use crate::core::style::{Condition, Direction, Look};
use crate::core::tree::{NodeKind, Tree};
use crate::platform::Modifiers;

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
#[derive(Clone)]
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
#[derive(Clone)]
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
pub(crate) type ItemHandler = Rc<dyn Fn(usize, &mut EventCx)>;

#[derive(Clone)]
pub(crate) struct CollectionSpec {
    pub(crate) count: usize,
    /// Makes one for each place, as it keeps what it worked out for the viewport there.
    pub(crate) layout: Rc<dyn Fn() -> Box<dyn CollectionLayout>>,
    pub(crate) item: ItemBuilder,
    pub(crate) key: ItemKey,
    pub(crate) selecting: Option<Selecting>,
    pub(crate) on_open: Option<ItemHandler>,
}

/// `K` is what tells its items apart.
pub struct Collection<K> {
    common: Common,
    look: Look,
    interaction: Interaction,
    key: Rc<dyn Fn(usize) -> K>,
    spec: CollectionSpec,
}

// Deriving it would ask for keys that are `Clone`.
impl<K> Clone for Collection<K> {
    fn clone(&self) -> Self {
        Self {
            common: self.common.clone(),
            look: self.look.clone(),
            interaction: self.interaction.clone(),
            key: Rc::clone(&self.key),
            spec: self.spec.clone(),
        }
    }
}

/// `items` placed by `layout`, scrolling where they run past the box, which takes the room it
/// is given. `item` builds those in view and a little around it, those that come into view as it
/// scrolls, and all of them again with each view. The arrow keys move the focus among them. Its
/// padding scrolls with the items and keeps clear of the safe area.
///
/// An item keeps its state and the focus by its key while others come and go before it. Of a
/// range, such as `0..n`, they stay with the position.
pub fn collection<S: KeyedItems, E: IntoElement>(
    items: S,
    layout: impl CollectionLayout + Clone,
    item: impl Fn(&S::Item, &mut ViewCx) -> E + 'static,
) -> Rc<Collection<S::Key>> {
    let items = Rc::new(items);
    let (built, hashed, keyed) = (Rc::clone(&items), Rc::clone(&items), Rc::clone(&items));
    Rc::new(Collection {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        key: Rc::new(move |index| keyed.key(index)),
        spec: CollectionSpec {
            count: items.len(),
            layout: Rc::new(move || Box::new(layout.clone())),
            item: Rc::new(move |index, cx| item(built.get(index).borrow(), cx).into_element()),
            key: Rc::new(move |index| hash_of(hashed.key(index))),
            selecting: None,
            on_open: None,
        },
    })
}

impl<K: 'static> Collection<K> {
    /// Shows the items in `selection` as [`selected`](crate::InteractExt::selected), and runs
    /// with another when the user selects by presses or keys. The view keeps it up to date, and
    /// anything may change it. A press on something in an item that takes presses itself selects
    /// nothing.
    pub fn on_select(
        mut self: Rc<Self>,
        selection: &Selection<K>,
        handler: impl Fn(Selection<K>, &mut EventCx) + 'static,
    ) -> Rc<Self>
    where
        K: Clone + Eq + Hash,
    {
        let key = Rc::clone(&self.key);
        let selecting = Selecting::new(selection, self.spec.count, key, handler);
        Rc::make_mut(&mut self).spec.selecting = Some(selecting);
        self
    }

    /// Runs with the key of an item on a double click, or on Enter with the focus on it. In a
    /// dialog Enter is the dialog's.
    pub fn on_open(mut self: Rc<Self>, handler: impl Fn(K, &mut EventCx) + 'static) -> Rc<Self>
    where
        K: Clone + Eq + Hash,
    {
        let key = Rc::clone(&self.key);
        let on_open: ItemHandler = Rc::new(move |index, cx| handler(key(index), cx));
        Rc::make_mut(&mut self).spec.on_open = Some(on_open);
        self
    }
}

impl<K: 'static> Paint for Collection<K> {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl<K: 'static> Interact for Collection<K> {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl<K: 'static> Widget for Collection<K> {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let mut interaction = self.interaction.clone();
        interaction.state_source |= self.spec.selecting.is_some();
        let kind = Kind::Collection(self.spec.clone());
        Built::spec(kind, self.look.clone(), interaction)
    }
}

/// Holds the items built so far as its children.
pub(crate) struct CollectionNode {
    pub(crate) count: usize,
    pub(crate) layout: Box<dyn CollectionLayout>,
    pub(crate) item: ItemBuilder,
    pub(crate) key: ItemKey,
    pub(crate) selecting: Option<Selecting>,
    pub(crate) on_open: Option<ItemHandler>,
    /// The component whose view placed the collection.
    pub(crate) owner: ComponentId,
    /// By key, the index and node of each item built.
    pub(crate) built: HashMap<u64, (usize, usize)>,
    /// A new view placed it, so all items are to be built again.
    pub(crate) stale: bool,
    /// The count and keys as of when items were last built, once a new view placed it.
    pub(crate) before: Option<(usize, ItemKey)>,
    /// Where its content started as items were last placed, in the window.
    origin: Point,
    /// The item the focus is in, or was in last, by key and index: where Tab comes back to. It
    /// stays built wherever the collection scrolls.
    pub(crate) cursor: Option<(u64, usize)>,
    /// Whether it told that items share a key.
    pub(crate) told: bool,
}

impl CollectionNode {
    pub(crate) fn new(spec: CollectionSpec, owner: ComponentId) -> Self {
        Self {
            count: spec.count,
            layout: (spec.layout)(),
            item: spec.item,
            key: spec.key,
            selecting: spec.selecting,
            on_open: spec.on_open,
            owner,
            built: HashMap::new(),
            stale: true,
            before: None,
            origin: Point::default(),
            cursor: None,
            told: false,
        }
    }

    pub(crate) fn key(&self, index: usize) -> u64 {
        (self.key)(index)
    }

    /// The index of the item whose key has the hash `key`.
    pub(crate) fn position(&self, key: u64) -> Option<usize> {
        (0..self.count).find(|&index| self.key(index) == key)
    }

    /// Whether its items as wholes take presses and the focus.
    pub(crate) fn takes_items(&self) -> bool {
        self.selecting.is_some() || self.on_open.is_some()
    }

    /// Follows the cursor's item after items came and went, or keeps the index when it is gone.
    fn settle_cursor(&mut self) {
        let Some((key, index)) = self.cursor else {
            return;
        };
        if self.count == 0 {
            self.cursor = None;
        } else if index >= self.count || self.key(index) != key {
            let index = self.position(key).unwrap_or(index.min(self.count - 1));
            self.cursor = Some((self.key(index), index));
        }
    }
}

/// How far from items, in points, a press is still for them and not for what is behind.
const NEAR: f32 = 4.0;

impl Tree {
    fn collection_of(&self, index: usize) -> Option<&CollectionNode> {
        match &self.node(index).kind {
            NodeKind::Collection(collection) => Some(collection),
            _ => None,
        }
    }

    pub(crate) fn takes_items(&self, index: usize) -> bool {
        self.collection_of(index)
            .is_some_and(CollectionNode::takes_items)
    }

    /// The element node `index` shows: of a component, the root of its view.
    pub(crate) fn element_of(&self, mut index: usize) -> usize {
        while let NodeKind::Component(_) = self.node(index).kind
            && let Some(&child) = self.node(index).children.first()
        {
            index = child;
        }
        index
    }

    /// `item` tells whether the item of a collection that node `index` shows is selected; it is
    /// `None` where the collection takes no items as wholes.
    fn mark_item(&mut self, index: usize, item: Option<bool>) {
        let element = self.element_of(index);
        let node = self.node_mut(element);
        node.item = item;
        node.condition = node
            .condition
            .with(Condition::SELECTED, node.is_selected_by_view());
    }

    /// The innermost item on `path` that a collection takes as a whole, as the collection and
    /// the item's index.
    fn item_on(&self, path: &[usize]) -> Option<(usize, usize)> {
        path.windows(2).rev().find_map(|pair| {
            let collection = self.collection_of(pair[0]).filter(|c| c.takes_items())?;
            let (index, _) = collection
                .built
                .values()
                .find(|(_, node)| *node == pair[1])?;
            Some((pair[0], *index))
        })
    }

    /// The collection that takes a press on `path` for the selection, and the index of the item
    /// it is on, or `None` for a press beside the items.
    fn item_pressed(&self, path: &[usize], at: Point) -> Option<(usize, Option<usize>)> {
        let taker = path.iter().rfind(|&&i| self.node(i).takes_presses());
        if let Some(&taker) = taker
            && self.node(taker).item.is_some()
        {
            let (collection, item) = self.item_on(path)?;
            return Some((collection, Some(item)));
        }
        let &last = path.last()?;
        let collection = self.collection_of(last).filter(|c| c.takes_items())?;
        let node = self.node(last);
        let near = Rect::new(
            at.x - node.frame.x - node.padding.left + node.scroll.offset.x - NEAR,
            at.y - node.frame.y - node.padding.top + node.scroll.offset.y - NEAR,
            2.0 * NEAR,
            2.0 * NEAR,
        );
        let beside = collection.layout.items_in(near).is_empty();
        beside.then_some((last, None))
    }

    /// Selects what a press on `path` at `at` is for.
    pub(crate) fn select_pressed(
        &mut self,
        path: &[usize],
        at: Point,
        secondary: bool,
        modifiers: Modifiers,
        cx: &mut EventCx,
    ) {
        let Some((collection, item)) = self.item_pressed(path, at) else {
            return;
        };
        let pick = match item {
            None if secondary => return,
            None => Pick::Nothing,
            Some(item) if secondary => {
                let collection = self.collection_of(collection);
                let selecting = collection.and_then(|c| c.selecting.as_ref());
                if selecting.is_some_and(|s| (s.is_selected)(item)) {
                    return;
                }
                Pick::Only(item)
            }
            Some(item) if modifiers.shift => Pick::Through(item),
            Some(item) if modifiers.is_shortcut() => Pick::Toggle(item),
            Some(item) => Pick::Only(item),
        };
        self.pick(collection, pick, cx);
    }

    /// Returns false when nothing in collection `index` is selected.
    pub(crate) fn pick(&mut self, index: usize, pick: Pick, cx: &mut EventCx) -> bool {
        let collection = self.collection_of(index);
        let Some(selecting) = collection.and_then(|c| c.selecting.as_ref()) else {
            return false;
        };
        let handler = Rc::clone(&selecting.pick);
        cx.from = Some(index);
        handler(pick, cx);
        true
    }

    /// Opens the innermost item on `path`. Returns false when nothing does.
    pub(crate) fn open_item(&mut self, path: &[usize], cx: &mut EventCx) -> bool {
        let Some((index, item)) = self.item_on(path) else {
            return false;
        };
        let collection = self.collection_of(index);
        let Some(handler) = collection.and_then(|c| c.on_open.clone()) else {
            return false;
        };
        cx.from = Some(index);
        handler(item, cx);
        true
    }

    /// The node of the item of collection `index` that the focus is in.
    pub(crate) fn focused_item(&self, index: usize) -> Option<usize> {
        let path = self.focus.map(|focus| self.path_to(focus))?;
        let at = path.iter().position(|&i| i == index)?;
        path.get(at + 1).copied()
    }

    /// Of collection `index`, the item the focus goes to when it comes from outside: the one
    /// selected last, or else where it was before.
    pub(crate) fn entry(&self, index: usize) -> usize {
        let Some(collection) = self.collection_of(index) else {
            return 0;
        };
        let selecting = collection.selecting.as_ref();
        let last = selecting
            .filter(|_| self.focused_item(index).is_none())
            .and_then(|selecting| (selecting.last)());
        last.unwrap_or_else(|| collection.cursor.map_or(0, |(_, item)| item))
    }

    /// The item of collection `index` that `to` leads to from where the focus is in it.
    pub(crate) fn item_toward(&self, index: usize, to: Travel) -> Option<usize> {
        let collection = self.collection_of(index).filter(|c| c.count > 0)?;
        let Some((_, from)) = collection.cursor else {
            return Some(0);
        };
        let layout = &collection.layout;
        let (forward, view) = match to {
            Travel::By(toward) => return layout.neighbor(from, toward),
            Travel::First => return Some(0),
            Travel::Last => return Some(collection.count - 1),
            Travel::Page { forward } => {
                let node = self.node(index);
                (forward, node.frame.inset(node.padding).size())
            }
        };
        let start = layout.frame_of(from)?;
        let ways = if forward {
            [Toward::Down, Toward::Right]
        } else {
            [Toward::Up, Toward::Left]
        };
        ways.into_iter().find_map(|toward| {
            let far = |frame: Rect| match toward {
                Toward::Down | Toward::Up => (frame.y - start.y).abs() + frame.height > view.height,
                _ => (frame.x - start.x).abs() + frame.width > view.width,
            };
            let mut to = layout.neighbor(from, toward)?;
            while let Some(next) = layout.neighbor(to, toward)
                && !layout.frame_of(next).is_none_or(far)
            {
                to = next;
            }
            Some(to)
        })
    }
}

/// How a key moves the focus among items.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Travel {
    By(Toward),
    First,
    Last,
    /// As far as shows at once.
    Page {
        forward: bool,
    },
}

impl Pass<'_> {
    /// Places the items in `view` and half a view around it, building those that are not yet,
    /// and drops the others.
    pub(crate) fn place_collection(&mut self, index: usize, view: Rect) {
        let (padding, content) = loop {
            let padding = self.tree.node(index).padding;
            let inner = view.inset(padding).size();
            let node = self.tree.node_mut(index);
            let NodeKind::Collection(collection) = &mut node.kind else {
                return;
            };
            let items = collection.layout.prepare(inner, collection.count);
            collection.settle_cursor();
            let content = Size {
                width: items.width + padding.horizontal(),
                height: items.height + padding.vertical(),
            };
            if !self.tree.make_bar_room(index, content) {
                break (padding, content);
            }
        };
        self.settle_scroll(index, content, view);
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
        let mut keys = HashSet::new();
        for (key, i, _) in &mut wanted {
            if !keys.insert(*key) {
                if !std::mem::replace(&mut collection.told, true) {
                    eprintln!("[lorius] collection: item {i} has the key of another");
                }
                *key = hash_of((*key, *i));
            }
        }
        let takes_items = collection.takes_items();
        let selected: Vec<bool> = wanted
            .iter()
            .map(|&(_, i, _)| {
                let selecting = collection.selecting.as_ref();
                selecting.is_some_and(|selecting| (selecting.is_selected)(i))
            })
            .collect();
        let stale = std::mem::take(&mut collection.stale);
        let (before, origin) = (collection.before.take(), collection.origin);
        let mut known: Option<HashSet<u64>> = None;
        let mut is_known = |key: u64| {
            let keys = || {
                let keys = before
                    .iter()
                    .flat_map(|(count, key)| (0..*count).map(move |i| key(i)));
                keys.collect()
            };
            known.get_or_insert_with(keys).contains(&key)
        };
        let mut previous = std::mem::take(&mut collection.built);
        let (item, owner) = (Rc::clone(&collection.item), collection.owner);

        let mut built = HashMap::new();
        let mut children = Vec::with_capacity(wanted.len());
        for ((key, i, frame), selected) in wanted.into_iter().zip(selected) {
            let node = match previous.remove(&key) {
                Some((was, node)) if was == i && !stale => node,
                kept => {
                    let uses = OnceCell::new();
                    let mut cx = ViewCx {
                        tree: self.tree,
                        id: owner,
                        uses: &uses,
                    };
                    let element = item(i, &mut cx);
                    let old = kept.map(|(_, node)| node);
                    let node = self.tree.reconcile(element, old, text_style, owner, uses);
                    let is_new = old.is_none() && self.tree.appears_slowly(node);
                    if is_new && (!stale || is_known(key)) {
                        self.tree.was_there(node);
                    }
                    node
                }
            };
            self.tree.node_mut(node).parent = Some(index);
            self.tree.come_back(index, node, Some(key));
            self.tree.mark_item(node, takes_items.then_some(selected));
            built.insert(key, (i, node));
            children.push(node);
            let frame = Rect {
                x: view.x + padding.left + frame.x - offset.x,
                y: view.y + padding.top + frame.y - offset.y,
                ..frame
            };
            self.place(node, frame, Reach::default());
        }
        for (key, (_, node)) in previous {
            let is_out_of_view = |tree: &Tree| match &tree.node(index).kind {
                NodeKind::Collection(collection) => collection.position(key).is_some(),
                _ => false,
            };
            if stale && self.tree.leaves_slowly(node) && !is_out_of_view(self.tree) {
                self.tree.take_away_as(node, Some(key), origin);
            } else {
                self.tree.remove(node);
            }
        }
        let node = self.tree.node_mut(index);
        node.children = children;
        let origin = node.content_origin();
        if let NodeKind::Collection(collection) = &mut node.kind {
            collection.built = built;
            collection.origin = origin;
        }
    }
}
