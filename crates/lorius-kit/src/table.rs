/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::hash::Hash;
use std::rc::Rc;

use lorius_gfx::Point;
use lorius_ui::{
    Align, Built, ColumnState, Common, Condition, Element, ElementExt, EventCx, Heading, Icon,
    Interact, InteractExt, Interaction, Justify, KeyedItems, ListLayout, Look, Paint, PaintExt,
    Selection, Sort, SortOrder, Style, TableColumn, TextStyle, ViewCx, Widget, icon, row, style,
    text,
};

use crate::list_row::highlighted;
use crate::made::{Part, made};
use crate::menu::menu;
use crate::slider::part;
use crate::tabs::DROP_LINE;
use crate::theme::{Theme, rim, soft, theme};

const LINE: f32 = 1.0;
/// Of the lines between headings.
const HANDLE: f32 = 12.0;

#[derive(Clone)]
struct Dress {
    header: Style,
    heading: Style,
    title: Style,
    /// Of a title that a press sorts by, over `title`.
    sortable: Style,
    row: Style,
    cell: Style,
    handle: Style,
    pinned_line: Style,
}

impl Dress {
    fn new(theme: &Theme) -> Self {
        let (colors, styles) = (&theme.colors, &theme.table);
        Self {
            header: style()
                .height(theme.row + 2.0)
                .background(colors.strip)
                .inner_shadow(Point { x: 0.0, y: -LINE }, 0.0, colors.line)
                .style(styles.header.clone()),
            heading: soft(theme)
                .padding_xy(8.0, 0.0)
                .when(Condition::FOCUS_VISIBLE, |v| {
                    v.border(theme.gloss.focus_rim, rim(colors.accent, colors.accent))
                })
                .style(styles.heading.clone()),
            title: soft(theme)
                .foreground(colors.ink_secondary)
                .text_style(TextStyle {
                    weight: 500,
                    ..theme.text
                })
                .gap(4.0)
                .align(Align::Center),
            sortable: style().when(Condition::HOVER_WITHIN, |v| v.foreground(colors.ink)),
            row: highlighted(theme)
                .min_height(theme.row)
                .text_style(theme.text)
                .style(styles.row.clone()),
            cell: style().padding_xy(8.0, 2.0).style(styles.cell.clone()),
            handle: soft(theme)
                .width(LINE)
                .height(HANDLE)
                .align_self(Align::Center)
                .background(colors.line)
                .when(Condition::HOVERED, |v| v.background(colors.ink_faint))
                .when(Condition::PRESSED, |v| v.background(colors.accent))
                .style(styles.handle.clone()),
            pinned_line: style()
                .width(LINE)
                .background(colors.line)
                .style(styles.pinned_line.clone()),
        }
    }
}

/// `T` is what a row shows, `K` what tells rows apart, and `C` what tells columns apart.
pub struct Table<T, K, C> {
    common: Common,
    look: Look,
    interaction: Interaction,
    table: Rc<lorius_ui::Table<T, K, C>>,
    rows: Option<ListLayout>,
}

// Deriving it would ask for a `T` and a `K` that are `Clone`.
impl<T, K, C> Clone for Table<T, K, C> {
    fn clone(&self) -> Self {
        Self {
            common: self.common.clone(),
            look: self.look.clone(),
            interaction: self.interaction.clone(),
            table: Rc::clone(&self.table),
            rows: self.rows.clone(),
        }
    }
}

/// `items` as rows with a cell in each of `columns`, made with
/// [`table_column`](lorius_ui::table_column), below their headings, as
/// [`table`](lorius_ui::table()) of lorius-ui lays them out. The rows are as high as the theme's
/// `row`. A click of the secondary button on the headings opens a menu of the columns that can be
/// hidden.
pub fn table<S: KeyedItems, C: Clone + Eq + Hash + 'static>(
    items: S,
    states: &[ColumnState<C>],
    columns: impl IntoIterator<Item = TableColumn<S::Item, C>>,
) -> Rc<Table<S::Item, S::Key, C>> {
    Rc::new(Table {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        table: lorius_ui::table(items, states, columns),
        rows: None,
    })
}

type Inner<T, K, C> = Rc<lorius_ui::Table<T, K, C>>;

impl<T, K: 'static, C: Clone> Table<T, K, C> {
    fn with(mut self: Rc<Self>, change: impl FnOnce(Inner<T, K, C>) -> Inner<T, K, C>) -> Rc<Self> {
        let own = Rc::make_mut(&mut self);
        own.table = change(Rc::clone(&own.table));
        self
    }

    /// Says what the rows are sorted by, for the heading of that column to show. The app sorts
    /// them.
    pub fn sorted(self: Rc<Self>, sort: impl Into<Option<Sort<C>>>) -> Rc<Self> {
        self.with(|table| table.sorted(sort))
    }

    /// Runs when the user presses the heading of a column that is
    /// [`sortable`](TableColumn::sortable), with what to sort by.
    pub fn on_sort(self: Rc<Self>, handler: impl Fn(Sort<C>, &mut EventCx) + 'static) -> Rc<Self> {
        self.with(|table| table.on_sort(handler))
    }

    /// Lets the user size, move and hide columns, and runs with the states of all when that
    /// changes any.
    pub fn on_columns_change(
        self: Rc<Self>,
        handler: impl Fn(Vec<ColumnState<C>>, &mut EventCx) + 'static,
    ) -> Rc<Self> {
        self.with(|table| table.on_columns_change(handler))
    }

    /// Shows the rows in `selection` as selected, and runs with another when the user selects.
    pub fn on_select(
        self: Rc<Self>,
        selection: &Selection<K>,
        handler: impl Fn(Selection<K>, &mut EventCx) + 'static,
    ) -> Rc<Self>
    where
        K: Clone + Eq + Hash,
    {
        self.with(|table| table.on_select(selection, handler))
    }

    /// Runs with the key of a row on a double click, or on Enter with the focus on it.
    pub fn on_open(self: Rc<Self>, handler: impl Fn(K, &mut EventCx) + 'static) -> Rc<Self>
    where
        K: Clone + Eq + Hash,
    {
        self.with(|table| table.on_open(handler))
    }

    /// How high the rows are and how far apart, in place of what the theme says.
    pub fn rows(mut self: Rc<Self>, layout: ListLayout) -> Rc<Self> {
        Rc::make_mut(&mut self).rows = Some(layout);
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

    fn build(&self, cx: &mut ViewCx) -> Built {
        let theme = theme(cx);
        let dress = made(&theme, Part::Table, |theme| Rc::new(Dress::new(theme)));
        let rows = self.rows.clone();
        let line = dress.pinned_line.layout.width.unwrap_or(LINE);
        let (worn, icons) = (Rc::clone(&dress), theme.icons);
        let mut element = Rc::clone(&self.table)
            .rows(rows.unwrap_or_else(|| ListLayout::rows(theme.row)))
            .heading(move |heading, _| {
                title_of(heading, &worn, [icons.ascending, icons.descending])
            })
            .column_menu(|items, _| menu(items))
            .header_style(dress.header.clone())
            .heading_style(dress.heading.clone())
            .row_style(dress.row.clone())
            .cell_style(dress.cell.clone())
            .handle(part(dress.handle.clone()))
            .pinned_line(line, part(dress.pinned_line.clone()))
            .drop_line(DROP_LINE, row([]).background(theme.colors.accent))
            .scrollbar(theme.colors.ink_faint)
            .look(self.look.clone());
        *Rc::make_mut(&mut element).interaction_mut() = self.interaction.clone();
        element.into()
    }
}

/// `arrows` are for what is sorted in ascending and in descending order.
fn title_of(heading: &Heading, dress: &Dress, arrows: [Icon; 2]) -> Element {
    let mut look = dress.title.clone();
    if heading.is_sortable {
        look = look.style(dress.sortable.clone());
    }
    let title: Element = text(heading.title.clone()).max_lines(1).shrink(1.0);
    let arrow = heading.sorted.map(|order| -> Element {
        let [ascending, descending] = arrows;
        icon(match order {
            SortOrder::Ascending => ascending,
            SortOrder::Descending => descending,
        })
        .size(12.0, 12.0)
    });
    // Beside the edge that the cells are at, the title is in line with them.
    let shown: Vec<Element> = if heading.justify == Justify::End {
        arrow.into_iter().chain([title]).collect()
    } else {
        [title].into_iter().chain(arrow).collect()
    };
    row([])
        .children(shown)
        .style(look)
        .inherit_state(Condition::HOVER_WITHIN)
}
