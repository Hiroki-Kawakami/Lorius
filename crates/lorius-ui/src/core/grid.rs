/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Cells in rows and columns.

use std::hash::Hash;
use std::ops::Range;
use std::rc::Rc;

use lorius_gfx::{Rect, Size};

use crate::core::arrange::{Arrange, Children};
use crate::core::component::ViewCx;
use crate::core::element::{
    Built, Common, Element, Interaction, IntoElement, Kind, Unshare, Widget, hash_of, impl_widget,
};
use crate::core::geometry::Sides;
use crate::core::layout::{Across, Growing, aligned, clamp, give, share};
use crate::core::style::{Align, Look};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sizing {
    Fitted,
    Fixed(f32),
    Share(f32),
}

/// How wide a column of a [`grid`] is, or how high a row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridTrack {
    sizing: Sizing,
    min: Option<f32>,
    max: Option<f32>,
    align: Option<Align>,
}

impl Default for GridTrack {
    fn default() -> Self {
        Self::fitted()
    }
}

impl GridTrack {
    fn new(sizing: Sizing) -> Self {
        Self {
            sizing,
            min: None,
            max: None,
            align: None,
        }
    }

    /// As large as the largest cell in it. A column gets narrower where the grid lacks room, if
    /// all in it [`shrink`](crate::ElementExt::shrink), as text does.
    pub fn fitted() -> Self {
        Self::new(Sizing::Fitted)
    }

    pub fn fixed(size: f32) -> Self {
        Self::new(Sizing::Fixed(size))
    }

    /// A share of the room that the others leave, by `weight`.
    pub fn share(weight: f32) -> Self {
        Self::new(Sizing::Share(weight.max(0.0)))
    }

    pub fn min(mut self, size: f32) -> Self {
        self.min = Some(size);
        self
    }

    pub fn max(mut self, size: f32) -> Self {
        self.max = Some(size);
        self
    }

    /// Where cells go across a column, or down a row, in place of what `align` of the grid says.
    /// That of a column is not for cells across several.
    pub fn align(mut self, align: Align) -> Self {
        self.align = Some(align);
        self
    }

    fn within(&self, size: f32) -> f32 {
        clamp(size, self.min, self.max)
    }

    fn weight(&self) -> f32 {
        match self.sizing {
            Sizing::Share(weight) => weight,
            Sizing::Fitted | Sizing::Fixed(_) => 0.0,
        }
    }
}

/// A row of a [`grid`], made with [`grid_row`].
#[derive(Clone)]
pub struct GridRow {
    cells: Vec<Element>,
    track: GridTrack,
    key: Option<u64>,
}

/// A row of a [`grid`]. Each of `cells` goes to the next column that no cell from a row above
/// reaches down into. [`empty`](crate::empty) leaves its place free.
pub fn grid_row<const N: usize>(cells: [Element; N]) -> GridRow {
    GridRow {
        cells: cells.into(),
        track: GridTrack::fitted(),
        key: None,
    }
}

impl GridRow {
    /// Adds cells after those there are.
    pub fn cells<E: IntoElement>(mut self, cells: impl IntoIterator<Item = E>) -> Self {
        let cells = cells.into_iter().map(IntoElement::into_element);
        self.cells.extend(cells);
        self
    }

    /// How high the row is, as high as its highest cell unless set.
    pub fn track(mut self, track: GridTrack) -> Self {
        self.track = track;
        self
    }

    /// Among the rows of the grid, the cells of the one with the same key in the last view are
    /// kept. Give it to rows that come and go.
    pub fn key(mut self, key: impl Hash) -> Self {
        self.key = Some(hash_of(key));
        self
    }

    /// The cells, told from those of other rows if the row has a key.
    fn told(&self) -> impl Iterator<Item = Element> {
        self.cells.iter().enumerate().map(|(at, cell)| {
            let mut cell = Rc::clone(cell);
            if let Some(row) = self.key {
                let own = cell.common().key.ok_or(at);
                Unshare::unshare(&mut cell).common_mut().key = Some(hash_of((row, own)));
            }
            cell
        })
    }
}

#[derive(Clone)]
pub struct Grid {
    common: Common,
    look: Look,
    interaction: Interaction,
    columns: Vec<GridTrack>,
    rows: Vec<GridRow>,
}

impl_widget!(Grid);

/// Cells in `rows` and in columns that are as wide in all of them. Each fills its place unless
/// [`align`](crate::ElementExt::align) says otherwise.
pub fn grid<const N: usize>(rows: [GridRow; N]) -> Rc<Grid> {
    Rc::new(Grid {
        common: Common::default(),
        look: Look::default(),
        interaction: Interaction::default(),
        columns: Vec::new(),
        rows: rows.into(),
    })
}

impl Grid {
    /// How wide columns are, from the first on. Others are as wide as their widest cell.
    pub fn columns(mut self: Rc<Self>, columns: impl IntoIterator<Item = GridTrack>) -> Rc<Self> {
        Rc::make_mut(&mut self).columns = columns.into_iter().collect();
        self
    }

    /// Adds rows below those there are.
    pub fn rows(mut self: Rc<Self>, rows: impl IntoIterator<Item = GridRow>) -> Rc<Self> {
        Rc::make_mut(&mut self).rows.extend(rows);
        self
    }
}

impl Widget for Grid {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn build(&self, _: &mut ViewCx) -> Built {
        let tracks = Rc::new(Tracks {
            columns: self.columns.clone(),
            rows: self
                .rows
                .iter()
                .map(|row| (row.cells.len(), row.track))
                .collect(),
        });
        let kind = Kind::Arranged {
            arrange: Rc::new(Cells(Rc::clone(&tracks))),
            tracks: Some(tracks),
            children: self.rows.iter().flat_map(GridRow::told).collect(),
        };
        Built::spec(kind, self.look.clone(), self.interaction.clone())
    }
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Tracks {
    columns: Vec<GridTrack>,
    /// With how many of the children are in each.
    rows: Vec<(usize, GridTrack)>,
}

/// A child where it is in the grid.
struct Cell {
    at: usize,
    columns: Range<usize>,
    rows: Range<usize>,
    align: (Align, Align),
}

struct Cells(Rc<Tracks>);

struct Plan {
    columns: Vec<GridTrack>,
    rows: Vec<GridTrack>,
    cells: Vec<Cell>,
    gaps: (f32, f32),
}

/// What tracks and the gaps between them take together.
fn length(sizes: &[f32], gap: f32) -> f32 {
    sizes.iter().sum::<f32>() + gap * sizes.len().saturating_sub(1) as f32
}

/// The size each of `tracks` wants to have for `items`, which are what it takes to hold a cell and
/// the tracks that is in.
fn wanted(tracks: &[GridTrack], mut items: Vec<(Range<usize>, f32)>, gap: f32) -> Vec<f32> {
    let least = tracks.iter().map(|track| match track.sizing {
        Sizing::Fixed(size) => track.within(size),
        Sizing::Fitted | Sizing::Share(_) => track.within(0.0),
    });
    let mut sizes: Vec<f32> = least.collect();
    items.sort_by_key(|(range, _)| range.len());
    for (range, size) in items {
        let missing = size - length(&sizes[range.clone()], gap);
        if missing <= 0.0 {
            continue;
        }
        let within = &tracks[range.clone()];
        let shares: f32 = within.iter().map(GridTrack::weight).sum();
        let is_fitted = |track: &&GridTrack| track.sizing == Sizing::Fitted;
        let fitted = within.iter().filter(is_fitted).count() as f32;
        for at in range {
            let track = &tracks[at];
            let part = match track.sizing {
                Sizing::Share(weight) if shares > 0.0 => missing * weight / shares,
                Sizing::Fitted if shares == 0.0 => missing / fitted,
                _ => continue,
            };
            sizes[at] = track.within(sizes[at] + part);
        }
    }
    sizes
}

/// Makes tracks that share room as large in proportion as leaves each at least what it wants.
fn in_proportion(tracks: &[GridTrack], sizes: &mut [f32]) {
    let shared = tracks.iter().zip(&*sizes);
    let shared = shared.filter(|(track, _)| track.weight() > 0.0);
    let unit = shared.fold(0.0f32, |unit, (track, size)| {
        unit.max(size / track.weight())
    });
    for (track, size) in tracks.iter().zip(sizes) {
        if track.weight() > 0.0 {
            *size = track.within(unit * track.weight());
        }
    }
}

/// Fits `sizes`, what tracks want, into `room`: those that share it get what the others leave.
/// Where the others lack room by themselves, those in `shrinks` give way.
fn fit(tracks: &[GridTrack], sizes: &mut [f32], room: f32, gap: f32, shrinks: &[bool]) {
    let room = room - gap * sizes.len().saturating_sub(1) as f32;
    let mut sharing = Vec::new();
    for (at, track) in tracks.iter().enumerate() {
        if let Sizing::Share(weight) = track.sizing {
            sizes[at] = track.within(0.0);
            if weight > 0.0 {
                sharing.push(Growing {
                    at,
                    base: 0.0,
                    weight,
                    limits: (track.min, track.max),
                });
            }
        }
    }
    share(room, sharing, sizes);
    let free = room - sizes.iter().sum::<f32>();
    if free < 0.0 {
        let weights = sizes.iter().zip(shrinks);
        let weights = weights.map(|(&size, &shrinks)| if shrinks { size } else { 0.0 });
        give(free, weights.collect(), |at| tracks[at].min, sizes);
    }
}

/// Where each of tracks of `sizes` starts.
fn starts(sizes: &[f32], gap: f32) -> Vec<f32> {
    let mut start = 0.0;
    let each = sizes.iter().map(|size| {
        let at = start;
        start += size + gap;
        at
    });
    each.collect()
}

/// The first column from `from` on that has `span` in a row free in row `row`, where those in
/// `taken` are free from the row it says on.
fn free_column(taken: &[usize], from: usize, span: usize, row: usize) -> usize {
    let is_taken = |column: usize| taken.get(column).is_some_and(|&until| until > row);
    let mut column = from;
    while let Some(blocked) = (column..column + span).rfind(|&c| is_taken(c)) {
        column = blocked + 1;
    }
    column
}

impl Cells {
    /// Finds where the children go, and has them reach the edges they are at.
    fn plan(&self, children: &mut Children) -> Plan {
        let Tracks { columns, rows } = &*self.0;
        let layout = children.box_layout();
        let gaps = (layout.gap_x.unwrap_or(0.0), layout.gap_y.unwrap_or(0.0));
        let given = (layout.align_x, layout.align_y);
        let mut columns = columns.clone();
        let mut cells = Vec::new();
        let mut taken: Vec<usize> = Vec::new();
        let mut slots = children.slots().into_iter();
        for (row, (count, track)) in rows.iter().enumerate() {
            let mut from = 0;
            for slot in slots.by_ref().take(*count).flatten() {
                let span = slot.columns.max(1);
                let column = free_column(&taken, from, span, row);
                from = column + span;
                let down = row..(row + slot.rows.max(1)).min(rows.len());
                if taken.len() < from {
                    taken.resize(from, 0);
                }
                taken[column..from].fill(down.end);
                if columns.len() < from {
                    columns.resize(from, GridTrack::fitted());
                }
                let Some(at) = slot.child else {
                    continue;
                };
                let own = children.layout(at);
                let of_column = columns[column].align.filter(|_| span == 1);
                let x = own.align_self_x.or(of_column).or(given.0);
                let y = own.align_self_y.or(track.align).or(given.1);
                let x = match x.unwrap_or_default() {
                    Align::Baseline => Align::Start,
                    align => align,
                };
                cells.push(Cell {
                    at,
                    columns: column..from,
                    rows: down,
                    align: (x, y.unwrap_or_default()),
                });
            }
        }
        let rows: Vec<GridTrack> = rows.iter().map(|(_, track)| *track).collect();
        let shares = |tracks: &[GridTrack]| tracks.iter().any(|track| track.weight() > 0.0);
        let (across, down) = (shares(&columns), shares(&rows));
        for cell in &cells {
            let at = |is_there: bool, side| if is_there { side } else { Sides::NONE };
            let sides = at(cell.columns.start == 0, Sides::LEFT)
                | at(cell.rows.start == 0, Sides::TOP)
                | at(across && cell.columns.end == columns.len(), Sides::RIGHT)
                | at(down && cell.rows.end == rows.len(), Sides::BOTTOM);
            children.reach_as_aligned(cell.at, cell.align, sides);
        }
        Plan {
            columns,
            rows,
            cells,
            gaps,
        }
    }
}

impl Plan {
    /// The widths of the columns within `width`, which they fill if `fills`.
    fn widths(&self, width: Option<f32>, fills: bool, children: &mut Children) -> Vec<f32> {
        let tracks = &self.columns;
        let settled = width.filter(|_| fills);
        let mut items = Vec::new();
        for cell in &self.cells {
            let mut within = tracks[cell.columns.clone()].iter();
            let matters = within.any(|track| match track.sizing {
                Sizing::Fitted => true,
                Sizing::Share(_) => settled.is_none(),
                Sizing::Fixed(_) => false,
            });
            if matters {
                let wanted = children.measure(cell.at, None, None).width;
                items.push((cell.columns.clone(), wanted));
            }
        }
        let mut sizes = wanted(tracks, items, self.gaps.0);
        if settled.is_none() {
            in_proportion(tracks, &mut sizes);
        }
        let lacks = |width: &f32| fills || length(&sizes, self.gaps.0) > width + 0.01;
        if let Some(width) = width.filter(lacks) {
            let shrinks = self.shrinking(children);
            fit(tracks, &mut sizes, width, self.gaps.0, &shrinks);
        }
        sizes
    }

    /// Which columns may be narrower than what is in them. Cells across several count only where
    /// there are no others.
    fn shrinking(&self, children: &Children) -> Vec<bool> {
        let shrinks = |cell: &Cell| children.layout(cell.at).shrink.unwrap_or(0.0) > 0.0;
        let columns = self.columns.iter().enumerate().map(|(column, track)| {
            let within = || self.cells.iter().filter(|c| c.columns.contains(&column));
            let mut alone = within().filter(|cell| cell.columns.len() == 1).peekable();
            track.sizing == Sizing::Fitted
                && if alone.peek().is_some() {
                    alone.all(shrinks)
                } else {
                    within().all(shrinks)
                }
        });
        columns.collect()
    }

    fn width_of(&self, cell: &Cell, widths: &[f32]) -> f32 {
        length(&widths[cell.columns.clone()], self.gaps.0)
    }

    /// The heights of the rows with columns of `widths`, filling `height` where it `fills` that,
    /// and how far below the top of each the baseline is that cells share.
    fn heights(
        &self,
        widths: &[f32],
        height: Option<f32>,
        fills: bool,
        children: &mut Children,
    ) -> (Vec<f32>, Vec<f32>) {
        let mut across = vec![Across::default(); self.rows.len()];
        let mut measured = Vec::with_capacity(self.cells.len());
        for cell in &self.cells {
            let width = self.width_of(cell, widths);
            let size = children.size_in(cell.at, width, None, cell.align);
            let above = (cell.align.1 == Align::Baseline)
                .then(|| children.baseline(cell.at, size).unwrap_or(size.height));
            across[cell.rows.start].add(0.0, above);
            measured.push((size.height, above));
        }
        let items = self
            .cells
            .iter()
            .zip(measured)
            .map(|(cell, (high, above))| {
                let lower = above.map_or(0.0, |above| across[cell.rows.start].above - above);
                (cell.rows.clone(), lower + high)
            });
        let tracks = &self.rows;
        let mut sizes = wanted(tracks, items.collect(), self.gaps.1);
        in_proportion(tracks, &mut sizes);
        let lacks = |height: &f32| fills || length(&sizes, self.gaps.1) > height + 0.01;
        if let Some(height) = height.filter(lacks) {
            let stays = vec![false; tracks.len()];
            fit(tracks, &mut sizes, height, self.gaps.1, &stays);
        }
        (sizes, across.iter().map(|across| across.above).collect())
    }
}

impl Arrange for Cells {
    fn measure(&self, width: Option<f32>, height: Option<f32>, children: &mut Children) -> Size {
        let plan = self.plan(children);
        let fills = children.fills_width;
        if !fills && plan.columns.iter().any(|track| track.weight() > 0.0) {
            children.pass.leave_open();
        }
        let widths = plan.widths(width, fills, children);
        let (heights, _) = plan.heights(&widths, height, false, children);
        Size {
            width: length(&widths, plan.gaps.0),
            height: length(&heights, plan.gaps.1),
        }
    }

    fn place(&self, size: Size, children: &mut Children) {
        let plan = self.plan(children);
        let widths = plan.widths(Some(size.width), true, children);
        let (heights, baselines) = plan.heights(&widths, Some(size.height), true, children);
        let (across, down) = (starts(&widths, plan.gaps.0), starts(&heights, plan.gaps.1));
        for cell in &plan.cells {
            let width = plan.width_of(cell, &widths);
            let height = length(&heights[cell.rows.clone()], plan.gaps.1);
            let size = children.size_in(cell.at, width, Some(height), cell.align);
            let (x, y) = (across[cell.columns.start], down[cell.rows.start]);
            let lower = if cell.align.1 == Align::Baseline {
                let above = children.baseline(cell.at, size).unwrap_or(size.height);
                baselines[cell.rows.start] - above
            } else {
                aligned(cell.align.1, height, size.height)
            };
            let x = x + aligned(cell.align.0, width, size.width);
            children.place(cell.at, Rect::new(x, y + lower, size.width, size.height));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_goes_to_tracks_as_they_say() {
        let tracks = [
            GridTrack::fitted(),
            GridTrack::share(1.0),
            GridTrack::share(3.0).max(60.0),
            GridTrack::fixed(20.0),
        ];
        let items = vec![(0..1, 30.0), (0..2, 50.0), (3..4, 90.0)];
        let mut sizes = wanted(&tracks, items, 5.0);
        assert_eq!(sizes, [30.0, 15.0, 0.0, 20.0]);
        in_proportion(&tracks, &mut sizes);
        assert_eq!(sizes, [30.0, 15.0, 45.0, 20.0]);
        fit(&tracks, &mut sizes, 145.0, 5.0, &[true; 4]);
        assert_eq!(sizes, [30.0, 20.0, 60.0, 20.0]);
        fit(&tracks, &mut sizes, 55.0, 5.0, &[true, false, false, false]);
        assert_eq!(sizes, [20.0, 0.0, 0.0, 20.0]);
    }

    #[test]
    fn cells_go_around_those_from_above() {
        assert_eq!(free_column(&[2, 1, 2], 0, 1, 1), 1);
        assert_eq!(free_column(&[2, 1, 2], 0, 2, 1), 3);
        assert_eq!(free_column(&[2, 1, 2], 0, 1, 2), 0);
    }
}
