/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Lists and grids of many items, of which only those in view are built.

use std::any::Any;
use std::cell::{OnceCell, RefCell};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::ops::Range;
use std::rc::Rc;

use lorius_gfx::{Point, Rect, Size};

use crate::behavior::select::{Pick, Selecting, Selection};
use crate::core::component::{EventCx, ViewCx};
use crate::core::element::{
    Built, Common, Element, Interact, Interaction, IntoElement, Kind, Paint, Widget, hash_of,
};
use crate::core::extents::Extents;
use crate::core::geometry::{Insets, RectExt};
use crate::core::items::KeyedItems;
use crate::core::layout::{Offer, Pass};
use crate::core::safe_area::Reach;
use crate::core::scrollbar::runs_past;
use crate::core::state::ComponentId;
use crate::core::style::{Condition, Direction, Look, TextStyle};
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

fn along(direction: Direction, point: Point) -> f32 {
    match direction {
        Direction::Row => point.x,
        Direction::Column => point.y,
    }
}

/// How long the lines of a layout are.
#[derive(Clone)]
enum Length {
    Fixed(f32),
    /// As long as what is in them. The collection measures that.
    Fitted(Rc<RefCell<Extents>>),
}

impl Length {
    fn fitted() -> Self {
        Self::Fitted(Rc::default())
    }

    fn step(length: f32, gap: f32) -> f32 {
        (length + gap).max(f32::EPSILON)
    }

    /// Returns how long all lines are together.
    fn arrange(&self, count: usize, columns: usize, gap: f32) -> f32 {
        match self {
            &Self::Fixed(length) => {
                let lines = count.div_ceil(columns) as f32;
                (lines * Self::step(length, gap) - gap).max(0.0)
            }
            Self::Fitted(extents) => {
                let mut extents = extents.borrow_mut();
                extents.arrange(count, columns, gap);
                extents.total() as f32
            }
        }
    }

    /// Where line `line` starts, and its length.
    fn line(&self, line: usize, gap: f32) -> (f32, f32) {
        match self {
            &Self::Fixed(length) => (line as f32 * Self::step(length, gap), length),
            Self::Fitted(extents) => {
                let extents = extents.borrow();
                (extents.start(line) as f32, extents.length(line) as f32)
            }
        }
    }

    /// The lines from `from` to `to`, maybe with one more on each side. The end may be past the
    /// last.
    fn lines_between(&self, from: f32, to: f32, gap: f32) -> Range<usize> {
        match self {
            &Self::Fixed(length) => {
                let step = Self::step(length, gap);
                let first = (from / step).floor().max(0.0) as usize;
                first..(to / step).ceil().max(0.0) as usize
            }
            Self::Fitted(extents) => {
                let extents = extents.borrow();
                extents.line_at(from.into())..extents.line_at(to.into()) + 1
            }
        }
    }

    /// Has it share its lengths with no other layout, and returns them if they are measured.
    fn detach(&mut self) -> Option<Rc<RefCell<Extents>>> {
        let Self::Fitted(extents) = self else {
            return None;
        };
        *extents = Rc::default();
        Some(Rc::clone(extents))
    }
}

/// What a collection measures for its layout.
struct Fitting {
    /// The way the lines follow each other.
    direction: Direction,
    extents: Rc<RefCell<Extents>>,
}

/// `None` for a layout that knows all frames by itself.
fn fitting_of(layout: &mut dyn Any) -> Option<Fitting> {
    let (direction, extents) = if let Some(list) = layout.downcast_mut::<ListLayout>() {
        (list.direction, list.length.detach())
    } else {
        let grid = layout.downcast_mut::<GridLayout>()?;
        (Direction::Column, grid.rows.detach())
    };
    extents.map(|extents| Fitting { direction, extents })
}

/// Items in a line.
#[derive(Clone)]
pub struct ListLayout {
    direction: Direction,
    length: Length,
    gap: f32,
    viewport: Size,
    count: usize,
}

impl ListLayout {
    fn along(direction: Direction, length: Length) -> Self {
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
        Self::along(Direction::Column, Length::Fixed(height))
    }

    /// Items `width` wide side by side, as high as the viewport.
    pub fn columns(width: f32) -> Self {
        Self::along(Direction::Row, Length::Fixed(width))
    }

    /// Items one above another, as wide as the viewport and each as high as what is in it, at
    /// least 1 point. Those that did not show yet count as high as the others on average, so
    /// the scroll bar is only about right until they do. Only as the layout of the collection
    /// itself are they measured, not as a part of another.
    pub fn fitted_rows() -> Self {
        Self::along(Direction::Column, Length::fitted())
    }

    /// Items side by side, as high as the viewport and each as wide as what is in it; see
    /// [`fitted_rows`](Self::fitted_rows).
    pub fn fitted_columns() -> Self {
        Self::along(Direction::Row, Length::fitted())
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }
}

impl CollectionLayout for ListLayout {
    fn prepare(&mut self, viewport: Size, count: usize) -> Size {
        self.viewport = viewport;
        self.count = count;
        let length = self.length.arrange(count, 1, self.gap);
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
        let lines = self.length.lines_between(from, to, self.gap);
        (lines.start..lines.end.min(self.count))
            .filter_map(|i| self.frame_of(i).map(|frame| (i, frame)))
            .filter(|(_, frame)| meets(*frame, rect))
            .collect()
    }

    fn frame_of(&self, index: usize) -> Option<Rect> {
        (index < self.count).then(|| {
            let (at, length) = self.length.line(index, self.gap);
            match self.direction {
                Direction::Column => Rect::new(0.0, at, self.viewport.width, length),
                Direction::Row => Rect::new(at, 0.0, length, self.viewport.height),
            }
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
    /// `None` where the rows are fitted.
    row_height: Option<Rc<dyn Fn(f32) -> f32>>,
    rows: Length,
    gap: Size,
    columns: usize,
    cell_width: f32,
    count: usize,
}

impl GridLayout {
    fn new(min_width: f32, row_height: Option<Rc<dyn Fn(f32) -> f32>>, rows: Length) -> Self {
        Self {
            min_width,
            row_height,
            rows,
            gap: Size::default(),
            columns: 1,
            cell_width: 0.0,
            count: 0,
        }
    }

    /// Cells at least `min_width` wide sharing the width, each row as high as `row_height` gives
    /// for the width they get.
    pub fn cells(min_width: f32, row_height: impl Fn(f32) -> f32 + 'static) -> Self {
        Self::new(min_width, Some(Rc::new(row_height)), Length::Fixed(1.0))
    }

    /// Cells at least `min_width` wide sharing the width, all in a row as high as what is in the
    /// highest of them; see [`fitted_rows`](ListLayout::fitted_rows).
    pub fn fitted_cells(min_width: f32) -> Self {
        Self::new(min_width, None, Length::fitted())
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
        self.cell_width = ((room - gaps) / self.columns as f32).max(0.0);
        if let Some(row_height) = &self.row_height {
            self.rows = Length::Fixed(row_height(self.cell_width).max(1.0));
        }
        self.count = count;
        Size {
            width: viewport.width,
            height: self.rows.arrange(count, self.columns, self.gap.height),
        }
    }

    fn items_in(&self, rect: Rect) -> Vec<(usize, Rect)> {
        let (from, to) = (rect.y, rect.y + rect.height);
        let rows = self.rows.lines_between(from, to, self.gap.height);
        let to = rows.end.saturating_mul(self.columns).min(self.count);
        (rows.start.saturating_mul(self.columns)..to)
            .filter_map(|i| self.frame_of(i).map(|frame| (i, frame)))
            .filter(|(_, frame)| meets(*frame, rect))
            .collect()
    }

    fn frame_of(&self, index: usize) -> Option<Rect> {
        let (row, column) = (index / self.columns, index % self.columns);
        (index < self.count).then(|| {
            let x = column as f32 * (self.cell_width + self.gap.width);
            let (y, height) = self.rows.line(row, self.gap.height);
            Rect::new(x, y, self.cell_width, height)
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

type LayoutMaker = Rc<dyn Fn() -> (Box<dyn CollectionLayout>, Option<Fitting>)>;

#[derive(Clone)]
pub(crate) struct CollectionSpec {
    pub(crate) count: usize,
    /// Makes one for each place, as it keeps what it worked out for the viewport there.
    layout: LayoutMaker,
    pub(crate) item: ItemBuilder,
    pub(crate) key: ItemKey,
    pub(crate) selecting: Option<Selecting>,
    pub(crate) on_open: Option<ItemHandler>,
    follows_end: bool,
    pub(crate) header: Option<Element>,
    across: Option<Across>,
}

/// How wide what the items show is together, in a given room. The items are as wide as the room
/// and stay there as that goes across.
pub(crate) type Across = Rc<dyn Fn(f32) -> f32>;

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
/// range, such as `0..n`, they stay with the position. By the keys, what shows also stays where
/// it is meanwhile, except at the start, where what comes shows.
pub fn collection<S: KeyedItems, E: IntoElement>(
    items: S,
    layout: impl CollectionLayout + Clone,
    item: impl Fn(&S::Item, &mut ViewCx) -> E + 'static,
) -> Rc<Collection<S::Key>> {
    collection_of(&Rc::new(items), layout, item)
}

/// As [`collection`], of `items` that something else holds too.
pub(crate) fn collection_of<S: KeyedItems, E: IntoElement>(
    items: &Rc<S>,
    layout: impl CollectionLayout + Clone,
    item: impl Fn(&S::Item, &mut ViewCx) -> E + 'static,
) -> Rc<Collection<S::Key>> {
    let (built, hashed, keyed) = (Rc::clone(items), Rc::clone(items), Rc::clone(items));
    Rc::new(Collection {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        key: Rc::new(move |index| keyed.key(index)),
        spec: CollectionSpec {
            count: items.len(),
            layout: Rc::new(move || {
                let mut layout = layout.clone();
                let fitting = fitting_of(&mut layout);
                (Box::new(layout), fitting)
            }),
            item: Rc::new(move |index, cx| {
                let one = built.get(index);
                item(std::borrow::Borrow::borrow(&one), cx).into_element()
            }),
            key: Rc::new(move |index| hash_of(hashed.key(index))),
            selecting: None,
            on_open: None,
            follows_end: false,
            header: None,
            across: None,
        },
    })
}

impl<K: 'static> Collection<K> {
    /// Shows the end at first, and stays there while items come or grow, until the user scrolls
    /// away from it; back at the end, it does so again.
    pub fn follow_end(mut self: Rc<Self>) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.follows_end = true;
        self
    }

    /// Shows `element` above the items, which scroll away below it. It is as high as it wants to
    /// be, and as wide as the content, with which it goes across. Tab reaches what is in it before
    /// the items.
    pub fn header(mut self: Rc<Self>, element: impl IntoElement) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.header = Some(element.into_element());
        self
    }

    pub(crate) fn across(mut self: Rc<Self>, across: Across) -> Rc<Self> {
        Rc::make_mut(&mut self).spec.across = Some(across);
        self
    }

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

/// Holds the items built so far as its children, and after them the header.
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
    /// The item being dragged, by key and index, which stays built as well.
    dragged: Option<(u64, usize)>,
    /// Whether it told that items share a key.
    pub(crate) told: bool,
    fitting: Option<Fitting>,
    pub(crate) follows_end: bool,
    header: Option<usize>,
    across: Option<Across>,
    placed: Option<Placed>,
    aim: Option<Aim>,
}

/// How a collection was when its items were last placed.
struct Placed {
    offset: Point,
    /// The offset at its end.
    most: Point,
    /// Where the first item would be, in the window.
    start: Point,
    /// What shows of it without its padding.
    room: Size,
    /// Whether it ran past its box across and down.
    past: (bool, bool),
    /// The lines measured, where they are.
    measured: Range<usize>,
}

impl Placed {
    fn is_at_end(&self) -> bool {
        self.offset.x > self.most.x - 1.0 && self.offset.y > self.most.y - 1.0
    }
}

/// An item to show, and where in the view.
#[derive(Clone, Copy)]
struct Aim {
    item: usize,
    stays: Stays,
}

impl CollectionNode {
    pub(crate) fn new(spec: CollectionSpec, owner: ComponentId) -> Self {
        let (layout, fitting) = (spec.layout)();
        Self {
            count: spec.count,
            layout,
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
            dragged: None,
            told: false,
            fitting,
            follows_end: spec.follows_end,
            header: None,
            across: spec.across,
            placed: None,
            aim: None,
        }
    }

    /// How far the items go across where the content is scrolled by `offset`.
    pub(crate) fn across(&self, offset: f32) -> f32 {
        if self.stays_across() { 0.0 } else { offset }
    }

    pub(crate) fn stays_across(&self) -> bool {
        self.across.is_some()
    }

    /// Takes the place of `old`, as a new view has it.
    pub(crate) fn replace(&mut self, old: &mut Self) {
        self.built = std::mem::take(&mut old.built);
        self.cursor = old.cursor;
        self.dragged = old.dragged;
        self.told = old.told;
        let shown = (old.count, Rc::clone(&old.key));
        self.before = old.before.take().or((!old.stale).then_some(shown));
        self.origin = old.origin;
        self.header = old.header;
        self.placed = old.placed.take();
        if let (Some(new), Some(old)) = (&self.fitting, &old.fitting)
            && new.direction == old.direction
        {
            new.extents.swap(&old.extents);
        }
    }

    /// Where each of `items`, given by key and the index each had, is now. Those far from where
    /// they were may be missed when most others are found nearer.
    fn find(&self, items: &[(u64, usize)]) -> Vec<Option<usize>> {
        let is_at = |key, i| i < self.count && self.key(i) == key;
        let mut found: Vec<Option<usize>> = items
            .iter()
            .map(|&(key, i)| is_at(key, i).then_some(i))
            .collect();
        let missing = items.iter().zip(&found).enumerate();
        let missing = missing.filter(|(_, (_, found))| found.is_none());
        let mut missing: HashMap<u64, usize> =
            missing.map(|(at, ((key, _), _))| (*key, at)).collect();
        let Some(from) = missing.values().min().map(|&at| items[at].1) else {
            return found;
        };
        let mut last = from.max(self.count);
        let mut step = 0;
        while step <= last && !missing.is_empty() {
            if 2 * missing.len() <= items.len() {
                last = last.min(2 * step + 64);
            }
            for i in [from.checked_sub(step), from.checked_add(step)] {
                if let Some(i) = i.filter(|&i| i < self.count)
                    && let Some(at) = missing.remove(&self.key(i))
                {
                    found[at] = Some(i);
                }
            }
            step += 1;
        }
        found
    }

    /// Has it show item `item` once it is placed again, if its lines are measured. Without
    /// `stays`, it does only if the item is where nothing is measured, at the end it comes in at
    /// from `offset`, where it is scrolled to.
    pub(crate) fn aim_at(&mut self, item: usize, stays: Option<Stays>, offset: Point) -> bool {
        let (Some(fitting), Some(placed)) = (&self.fitting, &self.placed) else {
            return false;
        };
        let extents = fitting.extents.borrow();
        let line = extents.line_of(item);
        if item >= self.count || stays.is_none() && placed.measured.contains(&line) {
            return false;
        }
        let is_after = extents.start(line) > f64::from(along(fitting.direction, offset));
        let nearest = if is_after {
            Stays::End
        } else {
            Stays::Start(0.0)
        };
        self.aim = Some(Aim {
            item,
            stays: stays.unwrap_or(nearest),
        });
        true
    }

    /// Of `point`, what is along the way its lines follow each other.
    pub(crate) fn along(&self, point: Point) -> f32 {
        let direction = self.fitting.as_ref().map(|fitting| fitting.direction);
        along(direction.unwrap_or(Direction::Column), point)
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

/// How something in a scroller goes with the content of that.
pub(crate) struct Goes {
    /// `None` where it stays. What goes across is covered up to this far in from the left.
    pub(crate) across: Option<f32>,
    pub(crate) down: bool,
}

/// How far from items, in points, a press is still for them and not for what is behind.
const NEAR: f32 = 4.0;

impl Tree {
    pub(crate) fn collection_of(&self, index: usize) -> Option<&CollectionNode> {
        match &self.node(index).kind {
            NodeKind::Collection(collection) => Some(collection),
            _ => None,
        }
    }

    /// Makes the header of collection `index` what `element` says.
    pub(crate) fn reconcile_header(
        &mut self,
        index: usize,
        element: Option<Element>,
        text_style: TextStyle,
        owner: ComponentId,
    ) {
        let old = self.header_of(index);
        let header = match element {
            Some(element) => {
                let node = self.reconcile(element, old, text_style, owner, OnceCell::new());
                self.node_mut(node).parent = Some(index);
                Some(node)
            }
            None => {
                if let Some(old) = old {
                    self.take_away(old);
                }
                None
            }
        };
        let children = &mut self.node_mut(index).children;
        children.retain(|&child| Some(child) != old);
        children.extend(header);
        if let Some(collection) = self.collection_mut(index) {
            collection.header = header;
        }
    }

    pub(crate) fn header_of(&self, index: usize) -> Option<usize> {
        self.collection_of(index)?.header
    }

    /// Where node `index` shows its items, if a header takes some of its box.
    pub(crate) fn below_header(&self, index: usize) -> Option<Rect> {
        self.header_of(index)?;
        let node = self.node(index);
        let above = node.padding.top.min(node.frame.height);
        Some(node.frame.inset(Insets {
            top: above,
            ..Insets::ZERO
        }))
    }

    /// Whether `child`, in node `index`, does not show at `point` for a header.
    pub(crate) fn is_under_header(&self, index: usize, child: usize, point: Point) -> bool {
        self.below_header(index)
            .is_some_and(|below| !below.contains(point) && self.header_of(index) != Some(child))
    }

    /// The collection with whose content node `index` has what is in it go across.
    pub(crate) fn goes_across_in(&self, index: usize) -> Option<usize> {
        self.node(index).goes_across?;
        self.steady_around(index)
    }

    /// The innermost collection around node `index` whose items stay as its content goes across.
    pub(crate) fn steady_around(&self, index: usize) -> Option<usize> {
        let mut at = index;
        loop {
            at = self.node(at).parent?;
            let collection = self.collection_of(at);
            if collection.is_some_and(CollectionNode::stays_across) {
                return Some(at);
            }
        }
    }

    /// How node `inside` goes with the content of scroller `index` around it.
    pub(crate) fn goes_with(&self, index: usize, inside: usize) -> Goes {
        let Some(collection) = self.collection_of(index) else {
            return Goes {
                across: Some(0.0),
                down: true,
            };
        };
        let mut across = collection.across.is_none().then_some(0.0);
        let mut at = inside;
        loop {
            let node = self.node(at);
            across = across.or(node.goes_across);
            match node.parent.filter(|&parent| parent != index) {
                Some(parent) => at = parent,
                None => break,
            }
        }
        Goes {
            across,
            down: collection.header != Some(at),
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

    /// Keeps the items that node `index` is in, and lets go of those kept for the drag before.
    pub(crate) fn keep_built(&mut self, index: usize) {
        for node in self.nodes.iter_mut().flatten() {
            if let NodeKind::Collection(collection) = &mut node.kind {
                collection.dragged = None;
            }
        }
        for pair in self.path_to(index).windows(2) {
            if let Some(collection) = self.collection_mut(pair[0]) {
                let mut built = collection.built.iter();
                let item = built.find(|(_, (_, node))| *node == pair[1]);
                collection.dragged = item.map(|(&key, &(i, _))| (key, i));
            }
        }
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
        let at = self.point_at(last, at);
        if self
            .below_header(last)
            .is_some_and(|below| !below.contains(at))
        {
            return None;
        }
        let across = collection.across(node.scroll.offset.x);
        let near = Rect::new(
            at.x - node.frame.x - node.padding.left + across - NEAR,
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
        let item = path.get(at + 1).copied()?;
        (self.header_of(index) != Some(item)).then_some(item)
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
        let hold = self.tree.hold(index);
        let Some(collection) = self.tree.collection_mut(index) else {
            return;
        };
        collection.settle_cursor();
        let mut making = Making::new(collection);
        let is_fitted = collection.fitting.is_some();
        let past = collection.placed.as_ref().map(|placed| placed.past);
        if is_fitted && let Some((across, down)) = past {
            // Else all items would be measured twice each time, without the bars and with them.
            let room = self.tree.bar_room(index, across, down);
            self.tree.set_bar_room(index, room);
        }

        let mut tried_without_bars = false;
        let (padding, content, past, offset, measured) = loop {
            self.make_header_room(index, view);
            let padding = self.tree.node(index).padding;
            let inner = view.inset(padding).size();
            let Some(mut items) = self.prepare_items(index, inner) else {
                return;
            };
            let (offset, measured) = if is_fitted {
                let fitted = self.fit_items(index, &mut making, &hold, view.size());
                items = self.prepare_items(index, inner).unwrap_or(items);
                fitted
            } else {
                (self.tree.held_offset(index, &hold), 0..0)
            };
            let collection = self.tree.collection_of(index);
            if let Some(across) = collection.and_then(|c| c.across.as_ref()) {
                items.width = across(inner.width).max(inner.width);
            }
            let content = Size {
                width: items.width + padding.horizontal(),
                height: items.height + padding.vertical(),
            };
            let past = (
                runs_past(content.width, view.width),
                runs_past(content.height, view.height),
            );
            let needed = self.tree.bar_room(index, past.0, past.1);
            let had = self.tree.node(index).scroll.bar_room;
            if had.zip(needed, f32::max) != needed && !tried_without_bars {
                tried_without_bars = true;
                self.tree.set_bar_room(index, needed);
            } else if !self.tree.make_bar_room(index, content) {
                break (padding, content, past, offset, measured);
            }
        };

        let most = Point {
            x: (content.width - view.width).max(0.0),
            y: (content.height - view.height).max(0.0),
        };
        let moved = self.tree.moved_by(index, &hold);
        let scroll = &mut self.tree.node_mut(index).scroll;
        scroll.offset = if hold.end { most } else { offset };
        // At its start, what is there moves as others come before it.
        let keeps = |from: f32, most: f32| if hold.end { most > 0.0 } else { from > 0.0 };
        if keeps(hold.from.x, most.x) {
            scroll.shift.x += moved.x;
        }
        if keeps(hold.from.y, most.y) {
            scroll.shift.y += moved.y;
        }
        self.settle_scroll(index, content, view);

        self.place_header(index, view, content);

        let node = self.tree.node(index);
        let offset = node.scroll.offset;
        let across = match &node.kind {
            NodeKind::Collection(collection) => collection.across(offset.x),
            _ => return,
        };
        let start = Point {
            x: view.x + padding.left - across,
            y: view.y + padding.top - offset.y,
        };
        let around = Rect::new(
            across - padding.left - view.width / 2.0,
            offset.y - padding.top - view.height / 2.0,
            view.width * 2.0,
            view.height * 2.0,
        );
        let mut wanted = match &node.kind {
            NodeKind::Collection(collection) => collection.items_to_place(around, &making),
            _ => return,
        };
        wanted.sort_by_key(|(i, _)| *i);
        let mut children = Vec::with_capacity(wanted.len());
        let mut built = HashMap::new();
        for (i, frame) in wanted {
            let node = self.make_item(index, &mut making, i);
            if let Some(key) = making.made.remove(&i).map(|(key, _)| key) {
                built.insert(key, (i, node));
            }
            children.push(node);
            self.place(node, frame.moved(start), Reach::default());
        }
        let unplaced = making
            .made
            .into_iter()
            .map(|(i, (key, node))| (key, (i, node)));
        for (key, (_, node)) in making.previous.into_iter().chain(unplaced) {
            let is_out_of_view = |tree: &Tree| {
                let collection = tree.collection_of(index);
                collection.is_some_and(|collection| collection.position(key).is_some())
            };
            if making.stale && self.tree.leaves_slowly(node) && !is_out_of_view(self.tree) {
                self.tree.take_away_as(node, Some(key), making.origin);
            } else {
                self.tree.remove(node);
            }
        }
        children.extend(self.tree.header_of(index));
        let node = self.tree.node_mut(index);
        node.children = children;
        let origin = node.content_origin();
        if let NodeKind::Collection(collection) = &mut node.kind {
            collection.built = built;
            collection.origin = origin;
            collection.placed = Some(Placed {
                offset,
                most,
                start,
                room: view.inset(padding).size(),
                past,
                measured,
            });
        }
    }

    /// Makes the room for the header of collection `index`, in `view`, part of its padding.
    fn make_header_room(&mut self, index: usize, view: Rect) {
        let Some(header) = self.tree.header_of(index) else {
            return;
        };
        let node = self.tree.node(index);
        let (inner, bar) = (view.inset(node.padding), node.scroll.bar_room.right);
        let shown = self.tree.element_of(header);
        let shown = self.tree.node_mut(shown);
        if std::mem::replace(&mut shown.over_bar, bar) != bar {
            shown.measured = Default::default();
        }
        let offer = Offer {
            width: Some(inner.width + bar),
            fills_width: true,
            ..Offer::UNLIMITED
        };
        let height = self.measure(header, offer, Reach::default()).height;
        let node = self.tree.node_mut(index);
        let had = std::mem::replace(&mut node.scroll.header, height);
        node.padding.top += height - had;
    }

    fn place_header(&mut self, index: usize, view: Rect, content: Size) {
        let Some(header) = self.tree.header_of(index) else {
            return;
        };
        let node = self.tree.node(index);
        let (padding, height) = (node.padding, node.scroll.header);
        let bar = node.scroll.bar_room.right;
        let inner = view.inset(padding);
        let collection = self.tree.collection_of(index);
        let (across, width) = match collection {
            Some(collection) if collection.across.is_none() => {
                let wide = content.width - padding.horizontal();
                (node.scroll.offset.x, wide.max(inner.width))
            }
            _ => (0.0, inner.width),
        };
        let frame = Rect::new(inner.x - across, inner.y - height, width + bar, height);
        self.place(header, frame, Reach::default());
    }

    fn prepare_items(&mut self, index: usize, room: Size) -> Option<Size> {
        let collection = self.tree.collection_mut(index)?;
        Some(collection.layout.prepare(room, collection.count))
    }

    /// Measures the lines that are in view and half a view around it, from the one that stays
    /// where it is on. Returns the offset at which it does, and the lines measured.
    fn fit_items(
        &mut self,
        index: usize,
        making: &mut Making,
        hold: &Hold,
        view: Size,
    ) -> (Point, Range<usize>) {
        let padding = self.tree.node(index).padding;
        let wanted = along(
            self.tree.direction_of(index),
            self.tree.held_offset(index, hold),
        );
        let Some((collection, fitting)) = self.tree.fitting_of(index) else {
            return (Point::default(), 0..0);
        };
        let (count, direction) = (collection.count, fitting.direction);
        let shared = Rc::clone(&fitting.extents);
        let (before, around, view) = match direction {
            Direction::Column => (padding.top, padding.vertical(), view.height),
            Direction::Row => (padding.left, padding.horizontal(), view.width),
        };
        let [before, around, view] = [before, around, view].map(f64::from);
        let most = |extents: &Extents| (extents.total() + around - view).max(0.0);

        let extents = shared.borrow();
        let lines = extents.len();
        let (base, stays) = if let Some(aim) = hold.aim {
            (extents.line_of(aim.item), aim.stays)
        } else if hold.end {
            (lines, Stays::Last)
        } else {
            let offset = f64::from(wanted);
            let held = hold.item.map(|(item, _)| extents.line_of(item));
            // From another line, it would move by what the lines between turn out to be.
            let held = held.filter(|&line| {
                extents.end(line) > offset && extents.start(line) < offset + view - around
            });
            let line = held
                .filter(|_| offset > 0.0)
                .unwrap_or_else(|| extents.line_at(offset));
            (line, Stays::Start(extents.start(line) - offset))
        };
        drop(extents);
        let offset_in = |extents: &Extents| {
            let offset = match stays {
                Stays::Start(by) => extents.start(base) - by,
                Stays::Center => {
                    let (start, end) = (extents.start(base), extents.end(base));
                    start - (view - around - (end - start)).max(0.0) / 2.0
                }
                Stays::End => {
                    let end = extents.end(base) - (view - around);
                    end.min(extents.start(base))
                }
                Stays::Last => f64::INFINITY,
            };
            offset.min(most(extents)).max(0.0)
        };

        let mut measured = base..base;
        let offset = loop {
            let extents = shared.borrow();
            let offset = offset_in(&extents);
            let from = offset - before - view / 2.0;
            let line = if measured.end < lines && extents.start(measured.end) < from + 2.0 * view {
                measured.end += 1;
                measured.end - 1
            } else if measured.start > 0 && extents.end(measured.start - 1) > from {
                measured.start -= 1;
                measured.start
            } else {
                break offset as f32;
            };
            let items = extents.items(line, count);
            drop(extents);
            let length = self.measure_line(index, making, items, direction);
            shared.borrow_mut().measured(line, length);
        };
        let offset = match direction {
            Direction::Column => Point { x: 0.0, y: offset },
            Direction::Row => Point { x: offset, y: 0.0 },
        };
        (offset, measured)
    }

    /// How long the longest of `items` wants to be.
    fn measure_line(
        &mut self,
        index: usize,
        making: &mut Making,
        items: Range<usize>,
        direction: Direction,
    ) -> f32 {
        items.fold(0.0, |longest: f32, i| {
            let node = self.make_item(index, making, i);
            let collection = self.tree.collection_of(index);
            let frame = collection.and_then(|c| c.layout.frame_of(i));
            let frame = frame.unwrap_or_default();
            longest.max(match direction {
                Direction::Column => {
                    let offer = Offer {
                        width: Some(frame.width),
                        fills_width: true,
                        ..Offer::UNLIMITED
                    };
                    self.measure(node, offer, Reach::default()).height
                }
                Direction::Row => {
                    let offer = Offer {
                        height: Some(frame.height),
                        fills_height: true,
                        ..Offer::UNLIMITED
                    };
                    self.measure(node, offer, Reach::default()).width
                }
            })
        })
    }

    /// The node of item `i`, built unless it is there and as the last view had it.
    fn make_item(&mut self, index: usize, making: &mut Making, i: usize) -> usize {
        if let Some(&(_, node)) = making.made.get(&i) {
            return node;
        }
        let text_style = self.tree.node(index).text_style;
        let Some(collection) = self.tree.collection_mut(index) else {
            unreachable!("collection node");
        };
        let mut key = collection.key(i);
        if !making.keys.insert(key) {
            if !std::mem::replace(&mut collection.told, true) {
                eprintln!("[lorius] collection: item {i} has the key of another");
            }
            key = hash_of((key, i));
        }
        let selecting = collection.selecting.as_ref();
        let selected = selecting.is_some_and(|selecting| (selecting.is_selected)(i));
        let selected = collection.takes_items().then_some(selected);
        let (item, owner) = (Rc::clone(&collection.item), collection.owner);
        let node = match making.previous.remove(&key) {
            Some((was, node)) if was == i && !making.stale => node,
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
                if is_new && (!making.stale || making.was_known(key)) {
                    self.tree.was_there(node);
                }
                node
            }
        };
        self.tree.node_mut(node).parent = Some(index);
        self.tree.come_back(index, node, Some(key));
        self.tree.mark_item(node, selected);
        making.made.insert(i, (key, node));
        node
    }
}

/// What stays where it is in the view while lines are measured.
#[derive(Clone, Copy)]
pub(crate) enum Stays {
    /// The start of a line, this far after the start of the view.
    Start(f64),
    /// The middle of a line, or its start where it is longer than the view.
    Center,
    /// The end of a line, at the end of the view, or its start where it is longer than that.
    End,
    /// The end of the last line.
    Last,
}

/// What of a collection is to stay where it shows as its items are placed.
struct Hold {
    /// The offset that was asked for.
    from: Point,
    end: bool,
    /// An item in view, by index, and where it was within the content.
    item: Option<(usize, Point)>,
    aim: Option<Aim>,
}

/// The items of a collection as one layout builds them.
struct Making {
    stale: bool,
    before: Option<(usize, ItemKey)>,
    /// The keys of `before`, once asked for.
    known: Option<HashSet<u64>>,
    origin: Point,
    /// Those built earlier that were not asked for yet, as in [`CollectionNode::built`].
    previous: HashMap<u64, (usize, usize)>,
    /// By index, the key and node of each.
    made: HashMap<usize, (u64, usize)>,
    keys: HashSet<u64>,
}

impl Making {
    fn new(collection: &mut CollectionNode) -> Self {
        Self {
            stale: std::mem::take(&mut collection.stale),
            before: collection.before.take(),
            known: None,
            origin: collection.origin,
            previous: std::mem::take(&mut collection.built),
            made: HashMap::new(),
            keys: HashSet::new(),
        }
    }

    /// Whether the last view had an item with `key`, in view or not.
    fn was_known(&mut self, key: u64) -> bool {
        let before = &self.before;
        let keys = || {
            let keys = before
                .iter()
                .flat_map(|(count, key)| (0..*count).map(move |i| key(i)));
            keys.collect()
        };
        self.known.get_or_insert_with(keys).contains(&key)
    }
}

impl CollectionNode {
    /// The items in `around`, the one that keeps the cursor and the one that is dragged, with
    /// their frames.
    fn items_to_place(&self, around: Rect, making: &Making) -> Vec<(usize, Rect)> {
        let mut items = self.layout.items_in(around);
        for (key, i) in self.cursor.into_iter().chain(self.dragged) {
            if (making.previous.contains_key(&key) || making.made.contains_key(&i))
                && !items.iter().any(|(item, _)| *item == i)
                && let Some(frame) = self.layout.frame_of(i)
            {
                items.push((i, frame));
            }
        }
        items
    }
}

impl Tree {
    fn collection_mut(&mut self, index: usize) -> Option<&mut CollectionNode> {
        match &mut self.node_mut(index).kind {
            NodeKind::Collection(collection) => Some(collection),
            _ => None,
        }
    }

    fn fitting_of(&self, index: usize) -> Option<(&CollectionNode, &Fitting)> {
        let collection = self.collection_of(index)?;
        Some((collection, collection.fitting.as_ref()?))
    }

    fn direction_of(&self, index: usize) -> Direction {
        let fitting = self.fitting_of(index);
        fitting.map_or(Direction::Column, |(_, fitting)| fitting.direction)
    }

    /// Finds what of collection `index` is to stay where it shows, and has the lengths measured
    /// go along with their items.
    fn hold(&mut self, index: usize) -> Hold {
        let from = self.node(index).scroll.offset;
        let aim = self.collection_mut(index).and_then(|c| c.aim.take());
        let mut hold = Hold {
            from,
            end: false,
            item: None,
            aim,
        };
        let Some(collection) = self.collection_of(index) else {
            return hold;
        };
        let Some(placed) = &collection.placed else {
            hold.end = collection.follows_end && aim.is_none();
            return hold;
        };
        let fitting = collection.fitting.as_ref();
        hold.end = aim.is_none()
            && if from == placed.offset {
                collection.follows_end && placed.is_at_end()
            } else {
                // The end is further or nearer than it seemed before the last lines were measured.
                !collection.stale
                    && fitting.is_some_and(|fitting| {
                        let most = along(fitting.direction, placed.most);
                        most > 0.0 && along(fitting.direction, from) >= most
                    })
            };

        let to_content = Point {
            x: -placed.start.x,
            y: -placed.start.y,
        };
        let mut built: Vec<(u64, usize, Rect)> = collection
            .built
            .iter()
            .map(|(&key, &(i, node))| (key, i, self.node(node).frame.moved(to_content)))
            .collect();
        built.sort_by_key(|(_, i, _)| *i);
        let now = if collection.stale {
            let items: Vec<_> = built.iter().map(|&(key, i, _)| (key, i)).collect();
            collection.find(&items)
        } else {
            built.iter().map(|&(_, i, _)| Some(i)).collect()
        };
        let stayed: Vec<(usize, usize, Rect)> = built
            .iter()
            .zip(now)
            .filter_map(|(&(_, was, frame), now)| Some((was, now?, frame)))
            .collect();
        if stayed.windows(2).any(|pair| pair[0].1 > pair[1].1) {
            // They are in another order, so there is nothing for all of them to stay with.
            return hold;
        }
        let ends = stayed.first().zip(stayed.last());
        if let Some(fitting) = fitting.filter(|_| collection.stale) {
            let ends = ends.map(|(first, last)| [(first.0, first.1), (last.0, last.1)]);
            let mut extents = fitting.extents.borrow_mut();
            extents.follow(ends, collection.count);
        }
        let room = placed.room;
        let offset = Point {
            x: collection.across(placed.offset.x),
            ..placed.offset
        };
        let shows = if hold.end {
            stayed.iter().rfind(|(_, _, frame)| {
                frame.x < offset.x + room.width && frame.y < offset.y + room.height
            })
        } else {
            stayed.iter().find(|(_, _, frame)| {
                frame.x + frame.width > offset.x && frame.y + frame.height > offset.y
            })
        };
        hold.item = shows.or(stayed.last()).map(|&(_, now, frame)| {
            (
                now,
                Point {
                    x: frame.x,
                    y: frame.y,
                },
            )
        });
        hold
    }

    /// How far the item held moved within the content of collection `index`.
    fn moved_by(&self, index: usize, hold: &Hold) -> Point {
        let moved = hold.item.and_then(|(item, was)| {
            let frame = self.collection_of(index)?.layout.frame_of(item)?;
            Some(Point {
                x: frame.x - was.x,
                y: frame.y - was.y,
            })
        });
        moved.unwrap_or_default()
    }

    /// The offset at which the item held is where it was in the view, maybe past the content.
    fn held_offset(&self, index: usize, hold: &Hold) -> Point {
        let moved = self.moved_by(index, hold);
        let held = |from: f32, moved: f32| if from > 0.0 { from + moved } else { from };
        Point {
            x: held(hold.from.x, moved.x),
            y: held(hold.from.y, moved.y),
        }
    }
}
