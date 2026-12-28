/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Cuts outlines into squares of pixels, each with the edges in it alone, for the GPU to find
//! how much of each pixel they cover.

/// How many pixels wide and high a tile is.
const TILE: f32 = 16.0;
/// The farthest pixels anything shows at without a clip: as large as a texture can be.
const FAR: f32 = 16384.0;

/// A box all pixels of which have the same edges to look at.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tile {
    pub(super) rect: [f32; 4],
    /// How often the outlines go around its top left.
    pub(super) winding: i32,
    pub(super) first: u32,
    pub(super) count: u32,
}

/// From one point to another, in pixels from the top left of the tile.
pub(super) type Edge = [f32; 4];

/// Part of an edge, within one tile across and down.
struct Piece {
    row: i32,
    /// One less than the first where it is left of all that shows.
    column: i32,
    edge: Edge,
}

pub(super) struct Tiler {
    rows: [i32; 2],
    columns: [i32; 2],
    pieces: Vec<Piece>,
}

/// How often what lies to the left goes around a point at a height in a row of tiles: changes at
/// heights, from the top. Where a line goes on from another both changes are at the same height,
/// and nothing is left of them.
#[derive(Default)]
struct Profile(Vec<(f32, i32)>);

impl Profile {
    fn add(&mut self, height: f32, by: i32) {
        let known = self.0.iter().rposition(|(at, _)| *at == height);
        match known {
            None => self.0.push((height, by)),
            Some(at) if self.0[at].1 == -by => {
                self.0.swap_remove(at);
            }
            Some(at) => self.0[at].1 += by,
        }
    }

    fn pass(&mut self, edge: &Edge) {
        self.add(edge[1], 1);
        self.add(edge[3], -1);
    }

    fn at_top(&self) -> i32 {
        let above = self.0.iter().filter(|(at, _)| *at <= 0.0);
        above.map(|(_, by)| by).sum()
    }

    fn below_top(&self) -> impl Iterator<Item = (f32, i32)> {
        let within = |(at, _): &(f32, i32)| *at > 0.0 && *at < TILE;
        self.0.iter().copied().filter(within)
    }
}

fn tile_of(at: f32) -> i32 {
    (at / TILE).floor() as i32
}

/// The part of `edge` whose coordinate `side` is from `low` to `high`, both within its own.
fn cut(edge: Edge, side: usize, low: f32, high: f32) -> Edge {
    let (from, to) = (edge[side], edge[side + 2]);
    let other = 1 - side;
    let (start, end) = (edge[other], edge[other + 2]);
    let at = |along: f32| {
        // Exact at both ends, for what goes on there to meet it.
        if along == from {
            start
        } else if along == to {
            end
        } else {
            let at = start + (along - from) * ((end - start) / (to - from));
            at.clamp(start.min(end), start.max(end))
        }
    };
    let (first, last) = if from <= to { (low, high) } else { (high, low) };
    let mut part = [0.0; 4];
    (part[side], part[side + 2]) = (first, last);
    (part[other], part[other + 2]) = (at(first), at(last));
    part
}

impl Tiler {
    /// For what shows in `bounds`.
    pub(super) fn new(bounds: Option<[f32; 4]>) -> Self {
        let [x, y, width, height] = bounds.unwrap_or([-FAR, -FAR, 2.0 * FAR, 2.0 * FAR]);
        let along = |start: f32, length: f32| {
            let end = ((start + length).min(FAR) / TILE).ceil() as i32;
            [tile_of(start.max(-FAR)), end - 1]
        };
        Self {
            rows: along(y, height),
            columns: along(x, width),
            pieces: Vec::new(),
        }
    }

    /// An outline that goes back from its last point to the first.
    pub(super) fn outline(&mut self, points: &[[f32; 2]]) {
        let Some(mut from) = points.last() else {
            return;
        };
        for to in points {
            self.edge([from[0], from[1], to[0], to[1]]);
            from = to;
        }
    }

    fn edge(&mut self, edge: Edge) {
        let (top, bottom) = (edge[1].min(edge[3]), edge[1].max(edge[3]));
        if top == bottom {
            return;
        }
        let first = tile_of(top).max(self.rows[0]);
        for row in first..=tile_of(bottom).min(self.rows[1]) {
            let start = row as f32 * TILE;
            let (low, high) = (top.max(start), bottom.min(start + TILE));
            if low < high {
                self.in_row(row, cut(edge, 1, low, high));
            }
        }
    }

    fn in_row(&mut self, row: i32, edge: Edge) {
        let (left, right) = (edge[0].min(edge[2]), edge[0].max(edge[2]));
        let start = self.columns[0] as f32 * TILE;
        if left < start {
            let part = if right <= start {
                edge
            } else {
                cut(edge, 0, left, start)
            };
            self.piece(row, self.columns[0] - 1, part);
        }
        if left == right {
            if left >= start {
                self.piece(row, tile_of(left), edge);
            }
            return;
        }
        for column in tile_of(left).max(self.columns[0])..=tile_of(right).min(self.columns[1]) {
            let start = column as f32 * TILE;
            let (low, high) = (left.max(start), right.min(start + TILE));
            if low < high {
                self.piece(row, column, cut(edge, 0, low, high));
            }
        }
    }

    fn piece(&mut self, row: i32, column: i32, edge: Edge) {
        // It neither covers anything nor changes what is right of it.
        if edge[1] == edge[3] || column > self.columns[1] {
            return;
        }
        let (x, y) = (column as f32 * TILE, row as f32 * TILE);
        self.pieces.push(Piece {
            row,
            column,
            edge: [edge[0] - x, edge[1] - y, edge[2] - x, edge[3] - y],
        });
    }

    /// Adds the edges to `edges` and calls `add` with the tiles, for which `first` counts from
    /// the start of `edges`. Those `covers` says no to, for how often they are gone around, are
    /// left out unless they have edges.
    pub(super) fn finish(
        mut self,
        edges: &mut Vec<Edge>,
        covers: impl Fn(i32) -> bool,
        mut add: impl FnMut(Tile),
    ) {
        self.pieces.sort_by_key(|piece| (piece.row, piece.column));
        let mut tile = |row: i32, columns: [i32; 2], profile: &Profile, pieces: &[Piece]| {
            let first = edges.len();
            for (height, by) in profile.below_top() {
                let edge = if by > 0 {
                    [0.0, height, 0.0, TILE]
                } else {
                    [0.0, TILE, 0.0, height]
                };
                edges.extend(std::iter::repeat_n(edge, by.unsigned_abs() as usize));
            }
            edges.extend(pieces.iter().map(|piece| piece.edge));
            let (winding, count) = (profile.at_top(), edges.len() - first);
            if count > 0 || covers(winding) {
                let across = (columns[1] - columns[0]) as f32 * TILE;
                add(Tile {
                    rect: [columns[0] as f32 * TILE, row as f32 * TILE, across, TILE],
                    winding,
                    first: first as u32,
                    count: count as u32,
                });
            }
        };
        for in_row in self.pieces.chunk_by(|a, b| a.row == b.row) {
            let row = in_row[0].row;
            let mut profile = Profile::default();
            let mut next = self.columns[0];
            for pieces in in_row.chunk_by(|a, b| a.column == b.column) {
                let column = pieces[0].column;
                if column > next {
                    tile(row, [next, column], &profile, &[]);
                }
                if column >= self.columns[0] {
                    tile(row, [column, column + 1], &profile, pieces);
                    next = column + 1;
                }
                pieces.iter().for_each(|piece| profile.pass(&piece.edge));
            }
            let end = self.columns[1] + 1;
            if end > next {
                tile(row, [next, end], &profile, &[]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiles(bounds: [f32; 4], outlines: &[&[[f32; 2]]]) -> (Vec<Tile>, Vec<Edge>) {
        let mut tiler = Tiler::new(Some(bounds));
        outlines.iter().for_each(|points| tiler.outline(points));
        let (mut tiles, mut edges) = (Vec::new(), Vec::new());
        tiler.finish(&mut edges, |winding| winding != 0, |tile| tiles.push(tile));
        (tiles, edges)
    }

    const ALL: [f32; 4] = [0.0, 0.0, 160.0, 160.0];

    #[test]
    fn what_is_full_takes_one_tile_for_each_row() {
        let square = [[8.0, 0.0], [120.0, 0.0], [120.0, 32.0], [8.0, 32.0]];
        let (tiles, edges) = tiles(ALL, &[&square]);
        assert_eq!((tiles.len(), edges.len()), (6, 4));
        assert_eq!(tiles[1].rect, [16.0, 0.0, 96.0, 16.0]);
        assert_eq!((tiles[1].winding.abs(), tiles[1].count), (1, 0));
    }

    #[test]
    fn nothing_is_left_beside_a_shape_wherever_its_corners_are() {
        for i in 0..200 {
            let turn = i as f32 * 0.37;
            let points: Vec<[f32; 2]> = (0..7)
                .map(|k| {
                    let (sin, cos) = (turn + k as f32 * 2.7).sin_cos();
                    [70.3 + cos * 61.7, 70.1 + sin * 63.1]
                })
                .collect();
            let (tiles, _) = tiles(ALL, &[&points]);
            let right = points.iter().map(|p| p[0]).fold(0.0, f32::max);
            for tile in &tiles {
                assert!(tile.rect[0] <= right, "{tile:?} beyond {right} at {i}");
            }
        }
    }

    #[test]
    fn what_is_out_of_sight_takes_no_tiles_but_counts() {
        let wide = [[-1e6, -1e6], [1e6, -1e6], [1e6, 1e6], [-1e6, 1e6]];
        let (seen, edges) = tiles([32.0, 32.0, 40.0, 20.0], &[&wide]);
        assert_eq!((seen.len(), edges.len()), (2, 0));
        assert_eq!(seen[0].rect, [32.0, 32.0, 48.0, 16.0]);
        let left = [[0.0, 0.0], [20.0, 0.0], [20.0, 160.0], [0.0, 160.0]];
        assert!(tiles([32.0, 32.0, 40.0, 20.0], &[&left]).0.is_empty());
    }
}
