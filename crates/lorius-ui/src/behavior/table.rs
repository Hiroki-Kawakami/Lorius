/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Rows of a collection in columns that the user can sort by, size, move and hide.

use std::cell::RefCell;
use std::hash::Hash;
use std::rc::Rc;

use lorius_gfx::{Rect, Size};

use crate::behavior::menu::{MenuItem, item};
use crate::behavior::open::OpenExt;
use crate::behavior::press::PressExt;
use crate::behavior::select::Selection;
use crate::behavior::tabs::{moved_to, reorders};
use crate::core::arrange::{Arrange, Arranged, Children, arranged};
use crate::core::collection::{Collection, ListLayout, collection_of};
use crate::core::component::{Component, EventCx, InitCx, ViewCx, component};
use crate::core::cursor::Cursor;
use crate::core::element::{
    Built, Common, Element, ElementExt, Flex, Interact, InteractExt, Interaction, IntoElement,
    Paint, Unshare, Widget, row, text,
};
use crate::core::events::{Drag, DragPhase};
use crate::core::flyout::Flyout;
use crate::core::items::KeyedItems;
use crate::core::state::{State, state};
use crate::core::style::{Align, Direction, Justify, Look, PaintExt, Style};
use crate::core::transfer::DataOffer;
use crate::platform::Button;
use crate::text::content::{IntoText, SharedText};

/// How wide the part at the end of a heading is that takes hold of it, in points.
const GRAB: f32 = 7.0;
/// The least room beside pinned columns, in points. With less, they scroll like the others.
const BESIDE: f32 = 48.0;

type CellBuilder<T> = Rc<dyn Fn(&T, &mut ViewCx) -> Element>;
type Make<T, K> = Rc<dyn Fn(ListLayout, CellBuilder<T>) -> Rc<Collection<K>>>;
type Dress<K> = Rc<dyn Fn(Rc<Collection<K>>) -> Rc<Collection<K>>>;
type SortHandler<C> = Rc<dyn Fn(Sort<C>, &mut EventCx)>;
type ChangeHandler<C> = Rc<dyn Fn(Vec<ColumnState<C>>, &mut EventCx)>;
type HeadingBuilder = Rc<dyn Fn(&Heading, &mut ViewCx) -> Element>;
type MenuBuilder = Rc<dyn Fn(Vec<MenuItem>, &mut ViewCx) -> Flyout>;

/// How a column of a [`table`] shows. Their order is that of the columns.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnState<C> {
    pub id: C,
    /// In points. While it is the [`width`](TableColumn::width) of the column, that can
    /// [`grow`](TableColumn::grow).
    pub width: f32,
    /// Only for a column that is [`hideable`](TableColumn::hideable).
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortOrder {
    Ascending,
    Descending,
}

impl SortOrder {
    pub fn reversed(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

/// What the rows of a [`table`] are sorted by.
#[derive(Debug, Clone, PartialEq)]
pub struct Sort<C> {
    pub column: C,
    pub order: SortOrder,
}

/// What a heading of a [`table`] is to show.
#[derive(Debug, Clone)]
pub struct Heading {
    pub title: SharedText,
    pub justify: Justify,
    /// Whether a press on it sorts by this column.
    pub is_sortable: bool,
    /// How the rows are sorted, if by this column.
    pub sorted: Option<SortOrder>,
}

// Deriving it would move the title out.
impl PartialEq for Heading {
    fn eq(&self, other: &Self) -> bool {
        *self.title == *other.title
            && self.justify == other.justify
            && self.is_sortable == other.is_sortable
            && self.sorted == other.sorted
    }
}

/// A column of a [`table`] of `T`, which `C` tells from the others.
pub struct TableColumn<T, C> {
    id: C,
    title: SharedText,
    cell: CellBuilder<T>,
    width: f32,
    min: f32,
    grow: f32,
    justify: Justify,
    pinned: bool,
    sorts: Option<SortOrder>,
    hideable: bool,
}

// Deriving it would ask for a `T` that is `Clone`.
impl<T, C: Clone> Clone for TableColumn<T, C> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            title: self.title.clone(),
            cell: Rc::clone(&self.cell),
            ..*self
        }
    }
}

/// A column headed `title`, in which `cell` builds what each row shows. It is 120 points wide
/// unless set. No two columns of a table have the same `id`.
pub fn table_column<T: 'static, C, E: IntoElement>(
    id: C,
    title: impl IntoText,
    cell: impl Fn(&T, &mut ViewCx) -> E + 'static,
) -> TableColumn<T, C> {
    TableColumn {
        id,
        title: title.into_text(),
        cell: Rc::new(move |of, cx| cell(of, cx).into_element()),
        width: 120.0,
        min: 32.0,
        grow: 0.0,
        justify: Justify::Start,
        pinned: false,
        sorts: None,
        hideable: false,
    }
}

impl<T, C> TableColumn<T, C> {
    /// How wide it is until the user changes that, and again after a double click on the end of
    /// its heading.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(0.0);
        self
    }

    /// The least the user can make it, in points. It is 32 unless set.
    pub fn min(mut self, width: f32) -> Self {
        self.min = width.max(0.0);
        self
    }

    /// The share of the room left beside all columns that it takes, until the user changes its
    /// width.
    pub fn grow(mut self, weight: f32) -> Self {
        self.grow = weight.max(0.0);
        self
    }

    /// Where the heading and the cells go in it.
    pub fn justify(mut self, justify: Justify) -> Self {
        self.justify = justify;
        self
    }

    /// Keeps it at the left, before those that are not pinned, while these scroll across. Where
    /// the pinned ones leave no room for others, they scroll too.
    pub fn pinned(mut self) -> Self {
        self.pinned = true;
        self
    }

    /// Lets the user sort by it, first in ascending order.
    pub fn sortable(self) -> Self {
        self.sortable_from(SortOrder::Ascending)
    }

    /// Lets the user sort by it, first in `order`.
    pub fn sortable_from(mut self, order: SortOrder) -> Self {
        self.sorts = Some(order);
        self
    }

    /// Lets the user hide it.
    pub fn hideable(mut self) -> Self {
        self.hideable = true;
        self
    }

    fn state(&self) -> ColumnState<C>
    where
        C: Clone,
    {
        ColumnState {
            id: self.id.clone(),
            width: self.width,
            hidden: false,
        }
    }
}

/// `T` is what a row shows, `K` what tells rows apart, and `C` what tells columns apart.
pub struct Table<T, K, C> {
    common: Common,
    look: Look,
    interaction: Interaction,
    make: Make<T, K>,
    select: Option<Dress<K>>,
    open: Option<Dress<K>>,
    layout: ListLayout,
    columns: Rc<[TableColumn<T, C>]>,
    states: Vec<ColumnState<C>>,
    sorted: Option<Sort<C>>,
    on_sort: Option<SortHandler<C>>,
    on_columns_change: Option<ChangeHandler<C>>,
    heading: Option<HeadingBuilder>,
    menu: Option<MenuBuilder>,
    styles: Styles,
    handle: Option<Element>,
    pinned_line: Option<(f32, Element)>,
    drop_line: Option<(f32, Element)>,
}

#[derive(Clone, Default)]
struct Styles {
    header: Style,
    heading: Style,
    row: Style,
    cell: Style,
}

// Deriving it would ask for a `T` and a `K` that are `Clone`.
impl<T, K, C: Clone> Clone for Table<T, K, C> {
    fn clone(&self) -> Self {
        Self {
            common: self.common.clone(),
            look: self.look.clone(),
            interaction: self.interaction.clone(),
            make: Rc::clone(&self.make),
            select: self.select.clone(),
            open: self.open.clone(),
            layout: self.layout.clone(),
            columns: Rc::clone(&self.columns),
            states: self.states.clone(),
            sorted: self.sorted.clone(),
            on_sort: self.on_sort.clone(),
            on_columns_change: self.on_columns_change.clone(),
            heading: self.heading.clone(),
            menu: self.menu.clone(),
            styles: self.styles.clone(),
            handle: self.handle.clone(),
            pinned_line: self.pinned_line.clone(),
            drop_line: self.drop_line.clone(),
        }
    }
}

/// `items` as rows with a cell in each of `columns`, below their headings, scrolling both ways
/// where they run past the box. The rows are the items of a [`collection`](crate::collection()),
/// with all that says of them.
///
/// `states` says how wide the columns are, in what order they are and which are hidden. The view
/// keeps it up to date from [`on_columns_change`](Table::on_columns_change). A column without a
/// state comes last as it was made, and a state without a column does nothing.
pub fn table<S: KeyedItems, C: Clone + Eq + Hash + 'static>(
    items: S,
    states: &[ColumnState<C>],
    columns: impl IntoIterator<Item = TableColumn<S::Item, C>>,
) -> Rc<Table<S::Item, S::Key, C>> {
    let items = Rc::new(items);
    let columns: Rc<[TableColumn<S::Item, C>]> = columns.into_iter().collect();
    Rc::new(Table {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        make: Rc::new(move |layout, build| {
            collection_of(&items, layout, move |one, cx| build(one, cx))
        }),
        select: None,
        open: None,
        layout: ListLayout::fitted_rows(),
        states: states_of(&columns, states),
        columns,
        sorted: None,
        on_sort: None,
        on_columns_change: None,
        heading: None,
        menu: None,
        styles: Styles::default(),
        handle: None,
        pinned_line: None,
        drop_line: None,
    })
}

/// The states of all `columns`, in the order they go in.
fn states_of<T, C: Clone + Eq>(
    columns: &[TableColumn<T, C>],
    given: &[ColumnState<C>],
) -> Vec<ColumnState<C>> {
    let mut states: Vec<ColumnState<C>> = Vec::with_capacity(columns.len());
    for state in given {
        let column = columns.iter().find(|column| column.id == state.id);
        if let Some(column) = column.filter(|_| states.iter().all(|known| known.id != state.id)) {
            states.push(ColumnState {
                id: state.id.clone(),
                width: state.width.max(0.0),
                hidden: state.hidden && column.hideable,
            });
        }
    }
    for column in columns {
        if states.iter().all(|known| known.id != column.id) {
            states.push(column.state());
        }
    }
    states
}

impl<T, K: 'static, C: Clone> Table<T, K, C> {
    /// Says what the rows are sorted by, for the heading of that column to show. The app sorts
    /// them.
    pub fn sorted(mut self: Rc<Self>, sort: impl Into<Option<Sort<C>>>) -> Rc<Self> {
        Rc::make_mut(&mut self).sorted = sort.into();
        self
    }

    /// Runs when the user presses the heading of a column that is
    /// [`sortable`](TableColumn::sortable), with what to sort by: that column, in the other
    /// order if the rows are sorted by it already.
    pub fn on_sort(
        mut self: Rc<Self>,
        handler: impl Fn(Sort<C>, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_sort = Some(Rc::new(handler));
        self
    }

    /// Lets the user drag the end of a heading to size the column, and a heading to move it among
    /// those that are pinned like it, and hide columns that are
    /// [`hideable`](TableColumn::hideable). Runs with the states of all columns when that changes
    /// any.
    pub fn on_columns_change(
        mut self: Rc<Self>,
        handler: impl Fn(Vec<ColumnState<C>>, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).on_columns_change = Some(Rc::new(handler));
        self
    }

    /// As [`Collection::on_select`], of rows.
    pub fn on_select(
        mut self: Rc<Self>,
        selection: &Selection<K>,
        handler: impl Fn(Selection<K>, &mut EventCx) + 'static,
    ) -> Rc<Self>
    where
        K: Clone + Eq + Hash,
    {
        let (selection, handler) = (selection.clone(), Rc::new(handler));
        let select: Dress<K> = Rc::new(move |rows| {
            let handler = Rc::clone(&handler);
            rows.on_select(&selection, move |next, cx| handler(next, cx))
        });
        Rc::make_mut(&mut self).select = Some(select);
        self
    }

    /// As [`Collection::on_open`], of rows.
    pub fn on_open(mut self: Rc<Self>, handler: impl Fn(K, &mut EventCx) + 'static) -> Rc<Self>
    where
        K: Clone + Eq + Hash,
    {
        let handler = Rc::new(handler);
        let open: Dress<K> = Rc::new(move |rows| {
            let handler = Rc::clone(&handler);
            rows.on_open(move |key, cx| handler(key, cx))
        });
        Rc::make_mut(&mut self).open = Some(open);
        self
    }

    /// How high the rows are and how far apart. Each is as high as its highest cell unless set.
    pub fn rows(mut self: Rc<Self>, layout: ListLayout) -> Rc<Self> {
        Rc::make_mut(&mut self).layout = layout;
        self
    }

    /// Shows what `heading` builds in place of the bare title. It can
    /// [`inherit`](InteractExt::inherit_state) the state of what takes the press.
    pub fn heading<E: IntoElement>(
        mut self: Rc<Self>,
        heading: impl Fn(&Heading, &mut ViewCx) -> E + 'static,
    ) -> Rc<Self> {
        let heading: HeadingBuilder = Rc::new(move |of, cx| heading(of, cx).into_element());
        Rc::make_mut(&mut self).heading = Some(heading);
        self
    }

    /// Opens what `menu` returns on a click of the secondary button on the headings, where a
    /// column can be hidden. It gets an item for each such column, which hides or shows that.
    pub fn column_menu<F: Into<Flyout>>(
        mut self: Rc<Self>,
        menu: impl Fn(Vec<MenuItem>, &mut ViewCx) -> F + 'static,
    ) -> Rc<Self> {
        Rc::make_mut(&mut self).menu = Some(Rc::new(move |items, cx| menu(items, cx).into()));
        self
    }

    /// Of what is behind all headings. Without padding, they are in line with the cells.
    pub fn header_style(mut self: Rc<Self>, style: Style) -> Rc<Self> {
        Rc::make_mut(&mut self).styles.header = style;
        self
    }

    pub fn heading_style(mut self: Rc<Self>, style: Style) -> Rc<Self> {
        Rc::make_mut(&mut self).styles.heading = style;
        self
    }

    /// Of the rows, which are as wide as the table however far it is scrolled. Without padding,
    /// the cells are in line with the headings.
    pub fn row_style(mut self: Rc<Self>, style: Style) -> Rc<Self> {
        Rc::make_mut(&mut self).styles.row = style;
        self
    }

    pub fn cell_style(mut self: Rc<Self>, style: Style) -> Rc<Self> {
        Rc::make_mut(&mut self).styles.cell = style;
        self
    }

    /// Shows `element` at the end of each heading where that can be dragged. It can
    /// [`inherit`](InteractExt::inherit_state) `HOVERED` and `PRESSED` from what takes hold of
    /// the end, which is wider.
    pub fn handle(mut self: Rc<Self>, element: impl IntoElement) -> Rc<Self> {
        Rc::make_mut(&mut self).handle = Some(element.into_element());
        self
    }

    /// Shows `element`, `width` points wide, at the end of the pinned columns while others are
    /// scrolled below them.
    pub fn pinned_line(mut self: Rc<Self>, width: f32, element: impl IntoElement) -> Rc<Self> {
        Rc::make_mut(&mut self).pinned_line = Some((width.max(0.0), element.into_element()));
        self
    }

    /// Shows `element`, `width` points wide, among the headings where a dragged column would go.
    pub fn drop_line(mut self: Rc<Self>, width: f32, element: impl IntoElement) -> Rc<Self> {
        Rc::make_mut(&mut self).drop_line = Some((width.max(0.0), element.into_element()));
        self
    }
}

impl<T: 'static, K: 'static, C: Clone + Eq + Hash + 'static> Paint for Table<T, K, C> {
    fn look_mut(&mut self) -> &mut Look {
        &mut self.look
    }
}

impl<T: 'static, K: 'static, C: Clone + Eq + Hash + 'static> Interact for Table<T, K, C> {
    fn interaction_mut(&mut self) -> &mut Interaction {
        &mut self.interaction
    }
}

impl<T: 'static, K: 'static, C: Clone + Eq + Hash + 'static> Widget for Table<T, K, C> {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        component(View(self.clone())).into()
    }
}

struct View<T, K, C>(Table<T, K, C>);

struct ViewState<C> {
    held: Rc<RefCell<Option<Held<C>>>>,
    dragging: State<bool>,
    /// Before which of the headings beside each other a dragged one would go.
    gap: State<Option<(Side, usize)>>,
}

/// A column whose width is dragged.
struct Held<C> {
    /// Where the pointer took hold of its end.
    from: f32,
    width: f32,
    /// As wide as all columns were, for the content not to slip away below the pointer.
    extent: f32,
    before: Vec<ColumnState<C>>,
    /// Those before, with each column as wide as it showed.
    shown: Vec<ColumnState<C>>,
    /// The states last told.
    last: Vec<ColumnState<C>>,
}

impl<T: 'static, K: 'static, C: Clone + Eq + Hash + 'static> Component for View<T, K, C> {
    type State = ViewState<C>;

    fn init(&self, _: &mut InitCx) -> ViewState<C> {
        ViewState {
            held: Rc::default(),
            dragging: state(false),
            gap: state(None),
        }
    }

    fn view(&self, own: &ViewState<C>, cx: &mut ViewCx) -> Element {
        let table = &self.0;
        cx.read(&own.dragging);
        let plan = Rc::new(table.plan(own.held.borrow().as_ref()));

        let row = {
            let (plan, columns) = (Rc::clone(&plan), Rc::clone(&table.columns));
            let styles = table.styles.clone();
            move |of: &T, cx: &mut ViewCx| -> Element {
                let cells = |cx: &mut ViewCx, tracks: &[Track]| -> Vec<Element> {
                    let cell = |track: &Track| {
                        let column = &columns[track.column];
                        cell(column, (column.cell)(of, cx), &styles.cell)
                    };
                    tracks.iter().map(cell).collect()
                };
                let pinned = cells(cx, &plan.pinned);
                let others = cells(cx, &plan.others);
                let groups = [(Side::Pinned, pinned), (Side::Others, others)]
                    .map(|(side, cells)| group(&plan, side, false, None, cells));
                let sides = Sides {
                    plan: Rc::clone(&plan),
                    line: None,
                };
                arranged(sides, [])
                    .children(groups)
                    .role("row")
                    .style(styles.row.clone())
            }
        };
        let mut rows = (table.make)(table.layout.clone(), Rc::new(row));
        for dress in table.select.iter().chain(&table.open) {
            rows = dress(rows);
        }
        let mover = table.on_columns_change.as_ref().map(|on_change| Mover {
            plan: Rc::clone(&plan),
            columns: Rc::clone(&table.columns),
            states: table.states.clone(),
            held: Rc::clone(&own.held),
            dragging: own.dragging.clone(),
            on_change: Rc::clone(on_change),
        });
        let wide = Rc::clone(&plan);
        let mut rows = rows
            .header(table.header(&plan, mover.as_ref(), &own.gap, cx))
            .across(Rc::new(move |room| wide.extent(room)))
            .role("table")
            .look(table.look.clone());
        let interaction = Rc::make_mut(&mut rows).interaction_mut();
        *interaction = table.interaction.clone();
        rows
    }
}

fn cell<T, C: Hash>(column: &TableColumn<T, C>, mut shown: Element, style: &Style) -> Element {
    let layout = &mut Unshare::unshare(&mut shown).common_mut().layout;
    layout.shrink.get_or_insert(1.0);
    row([shown])
        .align(Align::Center)
        .style(style.clone())
        .justify(column.justify)
        .clip()
        .role("cell")
        .key(&column.id)
}

/// Has nothing be dropped before or after `element` for it.
fn no_slot(mut element: Rc<Flex>) -> Rc<Flex> {
    Rc::make_mut(&mut element).interaction_mut().no_slot = true;
    element
}

fn group(
    plan: &Rc<Plan>,
    side: Side,
    handles: bool,
    line: Option<(usize, f32)>,
    children: Vec<Element>,
) -> Rc<Arranged> {
    let cells = Cells {
        plan: Rc::clone(plan),
        side,
        handles,
        line,
    };
    arranged(cells, []).children(children).clip()
}

impl<T: 'static, K: 'static, C: Clone + Eq + Hash + 'static> Table<T, K, C> {
    fn plan(&self, held: Option<&Held<C>>) -> Plan {
        let is_changed = held.is_some_and(|held| held.last != held.before);
        let shown = self.states.iter().filter(|state| !state.hidden);
        let track = |state: &ColumnState<C>| {
            let column = self.columns.iter().position(|c| c.id == state.id)?;
            let TableColumn {
                width, min, grow, ..
            } = self.columns[column];
            Some(Track {
                column,
                width: state.width.max(min),
                // Else what is dragged would not be where the pointer is.
                grow: if state.width == width && !is_changed {
                    grow
                } else {
                    0.0
                },
            })
        };
        let (pinned, others) = shown
            .filter_map(track)
            .partition(|track| self.columns[track.column].pinned);
        Plan {
            pinned,
            others,
            least: held.map_or(0.0, |held| held.extent),
            spans: RefCell::default(),
        }
    }

    fn header(
        &self,
        plan: &Rc<Plan>,
        mover: Option<&Mover<T, C>>,
        gap: &State<Option<(Side, usize)>>,
        cx: &mut ViewCx,
    ) -> Rc<Arranged> {
        let shown = cx.read(gap);
        let mut group = |side: Side| {
            let tracks = plan.tracks(side);
            let mut children: Vec<Element> = tracks
                .iter()
                .map(|track| self.heading_of(&self.columns[track.column], mover.is_some(), cx))
                .collect();
            if let Some(mover) = mover {
                let handles = tracks.iter().enumerate();
                let handles = handles.map(|(at, track)| {
                    let is_last = at + 1 == tracks.len();
                    self.handle_of(track, is_last, mover)
                });
                children.extend(handles);
            }
            let line = self.drop_line.as_ref().zip(shown);
            let line = line.filter(|(_, (of, _))| *of == side);
            let line = line.map(|((width, line), (_, before))| {
                children.push(no_slot(row([Rc::clone(line).grow(1.0)])));
                (before, *width)
            });
            let mut group = group(plan, side, mover.is_some(), line, children);
            if let Some(mover) = mover {
                group = group.drop_slots(Direction::Row);
                let ids = tracks.iter().map(|t| self.columns[t.column].id.clone());
                let ids: Rc<[C]> = ids.collect();
                let (mover, all) = (mover.clone(), Rc::clone(&ids));
                let gap = gap.clone();
                group = group.drop_effect(move |_, at| {
                    at.show(&gap, moved_to(at).map(|to| (side, to)));
                    at.effect
                });
                reorders(
                    Rc::make_mut(&mut group).interaction_mut(),
                    ids,
                    Rc::new(move |id, before, cx| mover.put(&id, before.as_ref(), &all, cx)),
                );
            }
            group
        };
        let groups = [group(Side::Pinned), group(Side::Others)];
        let line = self.pinned_line.as_ref();
        let sides = Sides {
            plan: Rc::clone(plan),
            line: line.map(|(width, _)| *width),
        };
        let header = arranged(sides, [])
            .children(groups)
            .children(line.map(|(_, element)| Rc::clone(element)))
            .role("header")
            .style(self.styles.header.clone());
        let hideable = self.columns.iter().any(|column| column.hideable);
        match (mover, &self.menu) {
            (Some(mover), Some(menu)) if hideable => {
                let (mover, menu) = (mover.clone(), Rc::clone(menu));
                header.context_menu(move |cx| menu(mover.items(), cx))
            }
            _ => header,
        }
    }

    fn heading_of(&self, column: &TableColumn<T, C>, moves: bool, cx: &mut ViewCx) -> Element {
        let sorted = self.sorted.as_ref().filter(|sort| sort.column == column.id);
        let sorted = sorted.map(|sort| sort.order);
        let heading = Heading {
            title: column.title.clone(),
            justify: column.justify,
            is_sortable: column.sorts.is_some() && self.on_sort.is_some(),
            sorted,
        };
        let shown = match &self.heading {
            Some(build) => build(&heading, cx),
            None => text(column.title.clone()).max_lines(1).into_element(),
        };
        let mut element = row([shown.shrink(1.0)])
            .align(Align::Center)
            .style(self.styles.heading.clone())
            .justify(column.justify)
            .clip()
            .role("column-header")
            .label(column.title.as_str())
            .state_source()
            .key(&column.id);
        if let Some(order) = sorted {
            element = element.value(match order {
                SortOrder::Ascending => "ascending",
                SortOrder::Descending => "descending",
            });
        }
        if let Some((first, on_sort)) = column.sorts.zip(self.on_sort.clone()) {
            let sort = Sort {
                column: column.id.clone(),
                order: sorted.map_or(first, SortOrder::reversed),
            };
            element = element.on_press(move |cx| on_sort(sort.clone(), cx));
        }
        if moves {
            let on = Rc::make_mut(&mut element).interaction_mut();
            let id = column.id.clone();
            on.gives = Some(Rc::new(move |_| DataOffer::new().value(id.clone())));
        }
        element
    }

    fn handle_of(&self, track: &Track, is_last: bool, mover: &Mover<T, C>) -> Element {
        let column = track.column;
        let (dragged, clicked) = (mover.clone(), mover.clone());
        no_slot(row([]).children(self.handle.clone()))
            .justify(if is_last {
                Justify::End
            } else {
                Justify::Center
            })
            .key(("handle", &self.columns[column].id))
            .role("splitter")
            .label(self.columns[column].title.as_str())
            .state_source()
            .cursor(Cursor::ResizeColumn)
            .drag_along(Direction::Row)
            .on_drag(move |drag, cx| dragged.follow(column, drag, cx))
            .on_click(move |click, cx| {
                if click.button == Button::Primary && click.count == 2 {
                    clicked.reset(column, cx);
                }
            })
    }
}

/// Changes columns as the user asks.
struct Mover<T, C> {
    plan: Rc<Plan>,
    columns: Rc<[TableColumn<T, C>]>,
    states: Vec<ColumnState<C>>,
    held: Rc<RefCell<Option<Held<C>>>>,
    dragging: State<bool>,
    on_change: ChangeHandler<C>,
}

// Deriving it would ask for a `T` that is `Clone`.
impl<T, C: Clone> Clone for Mover<T, C> {
    fn clone(&self) -> Self {
        Self {
            plan: Rc::clone(&self.plan),
            columns: Rc::clone(&self.columns),
            states: self.states.clone(),
            held: Rc::clone(&self.held),
            dragging: self.dragging.clone(),
            on_change: Rc::clone(&self.on_change),
        }
    }
}

impl<T: 'static, C: Clone + Eq + 'static> Mover<T, C> {
    fn tell(&self, states: Vec<ColumnState<C>>, cx: &mut EventCx) {
        if states != self.states {
            (self.on_change)(states, cx);
        }
    }

    /// Puts column `id` before `before`, or else after all of `among`.
    fn put(&self, id: &C, before: Option<&C>, among: &[C], cx: &mut EventCx) {
        let mut states = self.states.clone();
        let Some(from) = states.iter().position(|state| state.id == *id) else {
            return;
        };
        let moved = states.remove(from);
        let place = |id: &C| states.iter().position(|state| state.id == *id);
        let last = among.iter().rfind(|other| *other != id);
        let at = match before {
            Some(before) => place(before),
            None => last.and_then(place).map(|at| at + 1),
        };
        states.insert(at.unwrap_or(from), moved);
        self.tell(states, cx);
    }

    /// An item for each column that can be hidden.
    fn items(&self) -> Vec<MenuItem> {
        let shown = self.states.iter().filter(|state| !state.hidden).count();
        let item_of = |(at, state): (usize, &ColumnState<C>)| {
            let column = self.columns.iter().find(|c| c.id == state.id)?;
            let mover = self.clone();
            let item = item(column.title.clone())
                .checked(!state.hidden)
                .disabled(!state.hidden && shown == 1)
                .on_choose(move |cx| {
                    let mut states = mover.states.clone();
                    states[at].hidden = !states[at].hidden;
                    mover.tell(states, cx);
                });
            column.hideable.then_some(item)
        };
        self.states.iter().enumerate().filter_map(item_of).collect()
    }

    fn follow(&self, column: usize, drag: &Drag, cx: &mut EventCx) {
        if let Some(states) = self.dragged(column, drag) {
            (self.on_change)(states, cx);
        }
        match drag.phase {
            DragPhase::Start => self.dragging.set(true),
            DragPhase::Move => {}
            DragPhase::End | DragPhase::Cancel => {
                *self.held.borrow_mut() = None;
                self.dragging.set(false);
            }
        }
    }

    /// What `drag` of the end of column `column` changes the states to, if they are new.
    fn dragged(&self, column: usize, drag: &Drag) -> Option<Vec<ColumnState<C>>> {
        let (handle, width) = self.plan.handle(column)?;
        let at = handle + drag.position.x;
        let mut held = self.held.borrow_mut();
        if drag.phase == DragPhase::Start {
            let mut shown = self.states.clone();
            for state in &mut shown {
                let column = self.columns.iter().position(|c| c.id == state.id);
                let shows = column.and_then(|column| self.plan.handle(column));
                if let Some((_, width)) = shows {
                    state.width = width;
                }
            }
            *held = Some(Held {
                from: at,
                width,
                extent: self.plan.total()?,
                before: self.states.clone(),
                shown,
                last: self.states.clone(),
            });
            return None;
        }
        let held = held.as_mut()?;
        let states = match drag.phase {
            DragPhase::Cancel => held.before.clone(),
            DragPhase::End => return None,
            _ if at == held.from => held.before.clone(),
            _ => {
                let TableColumn { id, min, .. } = &self.columns[column];
                let mut states = held.shown.clone();
                let state = states.iter_mut().find(|state| state.id == *id)?;
                state.width = (held.width + at - held.from).max(*min);
                states
            }
        };
        (std::mem::replace(&mut held.last, states.clone()) != states).then_some(states)
    }

    fn reset(&self, column: usize, cx: &mut EventCx) {
        let TableColumn { id, width, .. } = &self.columns[column];
        let mut states = self.states.clone();
        if let Some(state) = states.iter_mut().find(|state| state.id == *id) {
            state.width = *width;
        }
        self.tell(states, cx);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Pinned,
    Others,
}

/// A column that shows.
#[derive(Debug, Clone, Copy)]
struct Track {
    column: usize,
    width: f32,
    grow: f32,
}

/// The columns that show, for the headings and all rows to have them at the same places.
struct Plan {
    pinned: Vec<Track>,
    others: Vec<Track>,
    /// How wide the content is at least.
    least: f32,
    /// As last asked for.
    spans: RefCell<Option<Rc<Spans>>>,
}

/// How wide the columns are in a given room.
#[derive(Debug)]
struct Spans {
    room: f32,
    pinned: Vec<f32>,
    others: Vec<f32>,
    /// Of all that are pinned.
    aside: f32,
    /// Of all.
    total: f32,
    /// Whether those that are pinned stay.
    stays: bool,
}

impl Plan {
    fn tracks(&self, side: Side) -> &[Track] {
        match side {
            Side::Pinned => &self.pinned,
            Side::Others => &self.others,
        }
    }

    fn spans(&self, room: f32) -> Rc<Spans> {
        let mut last = self.spans.borrow_mut();
        if let Some(spans) = last.as_ref().filter(|spans| spans.room == room) {
            return Rc::clone(spans);
        }
        let all = || self.pinned.iter().chain(&self.others);
        let wanted: f32 = all().map(|track| track.width).sum();
        let grows: f32 = all().map(|track| track.grow).sum();
        let free = if grows > 0.0 {
            (room - wanted).max(0.0) / grows
        } else {
            0.0
        };
        let widths = |tracks: &[Track]| -> Vec<f32> {
            let width = |track: &Track| track.width + free * track.grow;
            tracks.iter().map(width).collect()
        };
        let (pinned, others) = (widths(&self.pinned), widths(&self.others));
        let aside = pinned.iter().sum::<f32>();
        let spans = Rc::new(Spans {
            room,
            aside,
            total: aside + others.iter().sum::<f32>(),
            stays: aside + BESIDE <= room,
            pinned,
            others,
        });
        *last = Some(Rc::clone(&spans));
        spans
    }

    fn extent(&self, room: f32) -> f32 {
        self.spans(room).total.max(self.least)
    }

    fn total(&self) -> Option<f32> {
        Some(self.spans.borrow().as_ref()?.total)
    }

    /// Where what takes hold of the end of column `column` starts within the content, and how
    /// wide that column is.
    fn handle(&self, column: usize) -> Option<(f32, f32)> {
        let spans = Rc::clone(self.spans.borrow().as_ref()?);
        let sides = [(Side::Pinned, 0.0), (Side::Others, spans.aside)];
        sides.into_iter().find_map(|(side, start)| {
            let at = self.tracks(side).iter().position(|t| t.column == column)?;
            let widths = spans.widths(side);
            let end = start + widths[..=at].iter().sum::<f32>();
            Some((end - before_end(at, widths.len()), widths[at]))
        })
    }
}

/// How far before the end of column `at` of `count` side by side what takes hold of that starts.
/// The last one has it all inside, as nothing shows beyond.
fn before_end(at: usize, count: usize) -> f32 {
    if at + 1 == count { GRAB } else { GRAB / 2.0 }
}

impl Spans {
    fn widths(&self, side: Side) -> &[f32] {
        match side {
            Side::Pinned => &self.pinned,
            Side::Others => &self.others,
        }
    }

    /// Where the columns of `side` show once scrolled by `offset`, from where to where, and where
    /// the first of them starts.
    fn part(&self, side: Side, offset: f32) -> (f32, f32, f32) {
        let end = self.aside - if self.stays { 0.0 } else { offset };
        let split = end.clamp(0.0, self.room.max(0.0));
        match side {
            Side::Pinned => (0.0, split, end - self.aside),
            Side::Others => (split, self.room.max(split), self.aside - offset),
        }
    }
}

/// Places the pinned columns beside the others, and the line between them.
struct Sides {
    plan: Rc<Plan>,
    line: Option<f32>,
}

impl Arrange for Sides {
    fn measure(&self, width: Option<f32>, height: Option<f32>, children: &mut Children) -> Size {
        let spans = self.plan.spans(width.unwrap_or(0.0));
        let highest = [0, 1]
            .map(|group| children.measure_filling(group, width, height).height)
            .into_iter()
            .fold(0.0, f32::max);
        Size {
            width: width.unwrap_or(spans.total),
            height: highest,
        }
    }

    fn place(&self, size: Size, children: &mut Children) {
        let spans = self.plan.spans(size.width);
        let (offset, below) = children.around();
        for (at, side) in [Side::Pinned, Side::Others].into_iter().enumerate() {
            let (from, to, _) = spans.part(side, offset);
            children.go_across(
                at,
                match side {
                    _ if !spans.stays => Some(0.0),
                    Side::Pinned => None,
                    Side::Others => Some(spans.aside),
                },
            );
            children.place(at, Rect::new(from, 0.0, to - from, size.height));
        }
        let Some(line) = self.line else {
            return;
        };
        if spans.stays && spans.aside > 0.0 && offset > 0.0 {
            children.place(2, Rect::new(spans.aside - line, 0.0, line, below));
        } else {
            children.leave_out(2);
        }
    }
}

/// Places the cells of a row in the columns of `side`, or the headings and what takes hold of
/// their ends.
struct Cells {
    plan: Rc<Plan>,
    side: Side,
    handles: bool,
    /// Before which column the last child goes, and how wide that is.
    line: Option<(usize, f32)>,
}

impl Arrange for Cells {
    fn measure(&self, width: Option<f32>, height: Option<f32>, children: &mut Children) -> Size {
        let spans = self.plan.spans(width.unwrap_or(0.0));
        let widths = spans.widths(self.side);
        let cells = widths.iter().enumerate();
        let highest = cells.fold(0.0, |highest: f32, (at, &width)| {
            highest.max(children.measure_filling(at, Some(width), height).height)
        });
        Size {
            width: widths.iter().sum(),
            height: highest,
        }
    }

    fn place(&self, size: Size, children: &mut Children) {
        let Some(spans) = self.plan.spans.borrow().clone() else {
            return;
        };
        let (from, _, start) = spans.part(self.side, children.around().0);
        let widths = spans.widths(self.side);
        let mut x = start - from;
        for (at, &width) in widths.iter().enumerate() {
            children.place(at, Rect::new(x, 0.0, width, size.height));
            x += width;
            if self.handles {
                let handle = x - before_end(at, widths.len());
                let handle = Rect::new(handle, 0.0, GRAB, size.height);
                children.place(widths.len() + at, handle);
            }
        }
        if let Some((before, width)) = self.line {
            let at = start - from + widths[..before.min(widths.len())].iter().sum::<f32>();
            let at = (at - width / 2.0).min(size.width - width).max(0.0);
            let last = widths.len() * if self.handles { 2 } else { 1 };
            children.place(last, Rect::new(at, 0.0, width, size.height));
        }
    }
}

#[cfg(all(test, feature = "automation"))]
mod tests {
    use std::time::Duration;

    use lorius_gfx::Point;

    use super::*;
    use crate::automation::{TestApp, open};
    use crate::platform::{Modifiers, Pointer, PointerButton, WindowEvent};

    struct Page(State<Vec<ColumnState<char>>>);

    impl Component for Page {
        type State = ();

        fn init(&self, _: &mut InitCx) {}

        fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
            let states = self.0.clone();
            let columns = ['a', 'b', 'c'].map(|id| {
                table_column(id, id, |i: &usize, _: &mut ViewCx| text(i.to_string())).width(100.0)
            });
            table(0..9, &cx.read(&self.0), columns)
                .on_columns_change(move |next, _| states.set(next))
                .rows(ListLayout::rows(20.0))
                .heading_style(crate::style().height(20.0))
        }
    }

    fn mouse(x: f32) -> Pointer {
        Pointer::mouse(Point { x, y: 10.0 })
    }

    fn button(x: f32) -> PointerButton {
        PointerButton {
            pointer: mouse(x),
            button: Button::Primary,
            modifiers: Modifiers::default(),
            count: 1,
        }
    }

    #[test]
    fn a_dragged_heading_scrolls_across_near_the_edge() {
        let states = state(Vec::new());
        let mut app = open(Page(states.clone()), 150.0, 100.0);
        let place = |app: &mut TestApp, name: &str| {
            let frame = app.find(&format!("column-header '{name}'")).frame();
            (frame.x, frame.y)
        };
        app.send(WindowEvent::PointerDown(button(30.0)));
        app.send(WindowEvent::PointerMoved(mouse(60.0)));
        app.send(WindowEvent::PointerMoved(mouse(148.0)));
        for _ in 0..60 {
            app.advance(Duration::from_millis(16));
        }
        assert_eq!(place(&mut app, "c"), (50.0, 0.0));
        app.send(WindowEvent::PointerUp(button(148.0)));
        let order: String = states.get().iter().map(|state| state.id).collect();
        assert_eq!(order, "bca");
    }
}
