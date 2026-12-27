/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Small pictures packed into textures in rows. A row that has not been drawn from for long
//! makes room for others, once the GPU is done with it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Around each picture, so that sampling never reads a neighbor.
const PADDING: u32 = 1;
/// How many pictures of a window a row stays for without being drawn from.
const KEPT: u64 = 120;
const MAX_PAGES: usize = 8;

/// Numbers what is handed to the GPU, and knows how far it has got.
#[derive(Default)]
pub(crate) struct Frames {
    current: u64,
    done: Arc<AtomicU64>,
}

impl Frames {
    /// Starts another. What is returned is to run once the GPU is done with it.
    pub(crate) fn begin(&mut self) -> Box<dyn FnOnce() + Send> {
        self.current += 1;
        let (number, done) = (self.current, Arc::clone(&self.done));
        Box::new(move || {
            done.fetch_max(number, Ordering::Release);
        })
    }
}

/// Where a picture is. It goes stale when its row is given to others.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tile {
    pub(crate) page: usize,
    row: usize,
    generation: u64,
    pub(crate) x: u32,
    pub(crate) y: u32,
}

/// The row of an atlas that a picture is in, until that is given to others.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RowUse {
    page: u32,
    row: u32,
    generation: u64,
}

impl Tile {
    pub(crate) fn row(&self) -> RowUse {
        RowUse {
            page: self.page as u32,
            row: self.row as u32,
            generation: self.generation,
        }
    }
}

struct Row {
    y: u32,
    height: u32,
    /// Up to where it is filled.
    x: u32,
    used: u64,
    generation: u64,
}

#[derive(Default)]
struct Page {
    rows: Vec<Row>,
    bottom: u32,
}

/// The packing alone; the textures are the owner's, one of `size` squared for each page.
pub(crate) struct Atlas {
    size: u32,
    pages: Vec<Page>,
    generation: u64,
}

impl Atlas {
    pub(crate) fn new(size: u32) -> Self {
        Self {
            size,
            pages: Vec::new(),
            generation: 0,
        }
    }

    #[cfg(test)]
    fn is_live(&self, tile: &Tile) -> bool {
        let row = self.pages.get(tile.page).and_then(|p| p.rows.get(tile.row));
        row.is_some_and(|row| row.generation == tile.generation)
    }

    /// Notes that the frame being made draws `tile`. Returns false when it is stale.
    pub(crate) fn draw(&mut self, tile: &Tile, frames: &Frames) -> bool {
        self.keep(tile.row(), frames)
    }

    /// Notes that the frame being made draws from `row`. Returns false when what was there is
    /// gone.
    pub(crate) fn keep(&mut self, row: RowUse, frames: &Frames) -> bool {
        let page = self.pages.get_mut(row.page as usize);
        let found = page.and_then(|page| page.rows.get_mut(row.row as usize));
        let Some(found) = found.filter(|found| found.generation == row.generation) else {
            return false;
        };
        found.used = frames.current;
        true
    }

    /// Room for a picture; `None` when everything is in use or it is larger than a page.
    pub(crate) fn allocate(&mut self, width: u32, height: u32, frames: &Frames) -> Option<Tile> {
        let (width, height) = (width + PADDING, height + PADDING);
        if width > self.size || height > self.size {
            return None;
        }
        let done = frames.done.load(Ordering::Acquire);
        let old = done.min(frames.current.saturating_sub(KEPT));
        let (page, row) = self
            .row_with_room(width, height)
            .or_else(|| self.new_row(height))
            .or_else(|| self.reuse_row(height, old))
            .or_else(|| self.reuse_page(height, old))
            .or_else(|| self.new_page(height))
            .or_else(|| self.reuse_row(height, done))
            .or_else(|| self.reuse_page(height, done))?;
        let found = &mut self.pages[page].rows[row];
        found.used = frames.current;
        let tile = Tile {
            page,
            row,
            generation: found.generation,
            x: found.x,
            y: found.y,
        };
        found.x += width;
        Some(tile)
    }

    /// The lowest row that fits without wasting half of its height.
    fn row_with_room(&self, width: u32, height: u32) -> Option<(usize, usize)> {
        let fits = |row: &Row| {
            row.height >= height && row.height <= height * 2 && self.size - row.x >= width
        };
        self.rows()
            .filter(|(_, row)| fits(row))
            .min_by_key(|(_, row)| row.height)
            .map(|(at, _)| at)
    }

    fn rows(&self) -> impl Iterator<Item = ((usize, usize), &Row)> {
        self.pages.iter().enumerate().flat_map(|(p, page)| {
            let rows = page.rows.iter().enumerate();
            rows.map(move |(r, row)| ((p, r), row))
        })
    }

    fn new_row(&mut self, height: u32) -> Option<(usize, usize)> {
        // Letters of a few sizes then share rows.
        let height = height.next_multiple_of(4).min(self.size);
        let page = self
            .pages
            .iter()
            .position(|page| self.size - page.bottom >= height)?;
        self.generation += 1;
        let found = &mut self.pages[page];
        found.rows.push(Row {
            y: found.bottom,
            height,
            x: 0,
            used: 0,
            generation: self.generation,
        });
        found.bottom += height;
        Some((page, found.rows.len() - 1))
    }

    /// Empties the row drawn from longest ago, if that was no later than frame `until`.
    fn reuse_row(&mut self, height: u32, until: u64) -> Option<(usize, usize)> {
        let (page, row) = self
            .rows()
            .filter(|(_, row)| row.height >= height && row.height <= height * 2)
            .filter(|(_, row)| row.used <= until)
            .min_by_key(|(_, row)| row.used)
            .map(|(at, _)| at)?;
        self.generation += 1;
        let found = &mut self.pages[page].rows[row];
        found.x = 0;
        found.generation = self.generation;
        Some((page, row))
    }

    /// Empties a page none of whose rows was drawn from later than frame `until`.
    fn reuse_page(&mut self, height: u32, until: u64) -> Option<(usize, usize)> {
        let unused = |page: &Page| page.rows.iter().all(|row| row.used <= until);
        let page = self.pages.iter().position(unused)?;
        self.pages[page] = Page::default();
        self.new_row(height)
    }

    fn new_page(&mut self, height: u32) -> Option<(usize, usize)> {
        if self.pages.len() == MAX_PAGES {
            return None;
        }
        self.pages.push(Page::default());
        self.new_row(height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_do_not_overlap() {
        let mut atlas = Atlas::new(64);
        let mut frames = Frames::default();
        let _done = frames.begin();
        let mut taken: Vec<(Tile, u32, u32)> = Vec::new();
        for i in 0..40 {
            let (w, h) = (5 + i % 7, 6 + i % 5);
            let tile = atlas.allocate(w, h, &frames).unwrap();
            assert!(tile.x + w <= 64 && tile.y + h <= 64);
            for (other, ow, oh) in &taken {
                let apart = tile.page != other.page
                    || tile.x + w < other.x + 1
                    || other.x + ow < tile.x + 1
                    || tile.y + h < other.y + 1
                    || other.y + oh < tile.y + 1;
                assert!(apart, "{tile:?} {other:?}");
            }
            taken.push((tile, w, h));
        }
        assert!(taken.iter().all(|(tile, ..)| atlas.is_live(tile)));
        assert!(atlas.allocate(64, 10, &frames).is_none());
    }

    #[test]
    fn rows_make_room_only_once_the_gpu_is_done() {
        let mut atlas = Atlas::new(16);
        let mut frames = Frames::default();
        let first_done = frames.begin();
        let tiles: Vec<Tile> = (0..MAX_PAGES)
            .map(|_| atlas.allocate(15, 15, &frames).unwrap())
            .collect();
        assert!(atlas.allocate(15, 15, &frames).is_none(), "all in use");
        let _second = frames.begin();
        assert!(atlas.draw(&tiles[0], &frames));
        assert!(atlas.allocate(15, 15, &frames).is_none(), "not done yet");
        first_done();
        let tile = atlas.allocate(15, 15, &frames).unwrap();
        assert_ne!(tile.page, tiles[0].page, "in use by the second");
        assert!(atlas.is_live(&tiles[0]));
        assert!(!atlas.is_live(&tiles[tile.page]));
    }

    #[test]
    fn rows_unused_for_long_go_before_a_page_is_added() {
        let mut atlas = Atlas::new(16);
        let mut frames = Frames::default();
        frames.begin()();
        let old = atlas.allocate(15, 15, &frames).unwrap();
        for _ in 0..=KEPT {
            frames.begin()();
        }
        let tile = atlas.allocate(15, 15, &frames).unwrap();
        assert_eq!(tile.page, old.page);
        assert!(!atlas.is_live(&old));
        assert!(!atlas.keep(old.row(), &frames));
    }

    #[test]
    fn rows_that_are_kept_stay() {
        let mut atlas = Atlas::new(16);
        let mut frames = Frames::default();
        frames.begin()();
        let tile = atlas.allocate(15, 15, &frames).unwrap();
        for _ in 0..=KEPT {
            frames.begin()();
            assert!(atlas.keep(tile.row(), &frames));
        }
        assert_ne!(atlas.allocate(15, 15, &frames).unwrap().page, tile.page);
        assert!(atlas.is_live(&tile));
    }
}
