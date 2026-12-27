/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use super::pixels::{intersection, is_empty, union};

/// Each takes a run through what is drawn.
const MAX_RECTS: usize = 4;

/// Parts of a picture, in whole physical pixels: a few boxes that hold all that was added, and
/// may overlap.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Area {
    rects: Vec<[f32; 4]>,
    everything: bool,
}

fn size(rect: [f32; 4]) -> f32 {
    rect[2] * rect[3]
}

/// What a box around both holds that neither does.
fn waste(a: [f32; 4], b: [f32; 4]) -> f32 {
    size(union(a, b)) - size(a) - size(b) + size(intersection(a, b))
}

impl Area {
    pub fn everything() -> Self {
        Self {
            rects: Vec::new(),
            everything: true,
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.everything && self.rects.is_empty()
    }

    pub fn is_everything(&self) -> bool {
        self.everything
    }

    pub fn add(&mut self, other: &Area) {
        if other.everything {
            *self = Self::everything();
        }
        for &rect in &other.rects {
            self.add_pixels(rect);
        }
    }

    /// The boxes as left, top, width and height, cut off at the edges of a picture of `width` by
    /// `height`.
    pub fn within(&self, width: u32, height: u32) -> impl Iterator<Item = [u32; 4]> {
        let whole = [0.0, 0.0, width as f32, height as f32];
        let all = self.everything.then_some(whole);
        let rects = self.rects.iter().map(move |&r| intersection(r, whole));
        all.into_iter()
            .chain(rects)
            .filter(|&rect| !is_empty(rect))
            .map(|rect| rect.map(|side| side as u32))
    }

    pub(super) fn add_pixels(&mut self, [x, y, width, height]: [f32; 4]) {
        if self.everything || width <= 0.0 || height <= 0.0 {
            return;
        }
        let (left, top) = (x.floor(), y.floor());
        let mut added = [
            left,
            top,
            (x + width).ceil() - left,
            (y + height).ceil() - top,
        ];
        // What grows may come to touch others.
        while let Some(at) = self.rects.iter().position(|&r| waste(r, added) <= 0.0) {
            added = union(self.rects.swap_remove(at), added);
        }
        self.rects.push(added);
        if self.rects.len() > MAX_RECTS {
            self.join_nearest();
        }
    }

    fn join_nearest(&mut self) {
        let count = self.rects.len();
        let pairs = (0..count).flat_map(|a| (a + 1..count).map(move |b| (a, b)));
        let nearest = pairs.min_by(|&(a, b), &(c, d)| {
            let first = waste(self.rects[a], self.rects[b]);
            first.total_cmp(&waste(self.rects[c], self.rects[d]))
        });
        if let Some((a, b)) = nearest {
            let other = self.rects.swap_remove(b);
            self.rects[a] = union(self.rects[a], other);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(rects: &[[f32; 4]]) -> Area {
        let mut area = Area::default();
        for &rect in rects {
            area.add_pixels(rect);
        }
        area
    }

    #[test]
    fn boxes_far_apart_stay_so() {
        let area = of(&[[0.0, 0.0, 10.0, 10.0], [90.0, 90.0, 10.0, 10.0]]);
        let rects: Vec<_> = area.within(95, 100).collect();
        assert_eq!(rects, [[0, 0, 10, 10], [90, 90, 5, 10]]);
    }

    #[test]
    fn a_box_in_another_adds_nothing() {
        let area = of(&[[0.0, 0.0, 10.0, 10.0], [2.5, 2.5, 3.0, 3.0]]);
        assert_eq!(area, of(&[[0.0, 0.0, 10.0, 10.0]]));
    }

    #[test]
    fn there_are_only_a_few_boxes() {
        let rects: Vec<_> = (0..20).map(|i| [i as f32 * 20.0, 0.0, 5.5, 5.0]).collect();
        let area = of(&rects);
        let found: Vec<_> = area.within(1000, 1000).collect();
        assert!(found.len() <= MAX_RECTS);
        for i in 0..20 {
            let holds = |r: &[u32; 4]| r[0] <= i * 20 && i * 20 + 6 <= r[0] + r[2];
            assert!(found.iter().any(holds), "box {i} is in none of {found:?}");
        }
    }

    #[test]
    fn everything_is_all_there_is() {
        let mut area = of(&[[1.0, 1.0, 1.0, 1.0]]);
        area.add(&Area::everything());
        area.add_pixels([3.0, 3.0, 1.0, 1.0]);
        assert_eq!(area.within(8, 6).collect::<Vec<_>>(), [[0, 0, 8, 6]]);
    }
}
