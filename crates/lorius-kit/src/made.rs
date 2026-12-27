/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Looks made once for each theme, for all parts that look alike.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::theme::Theme;
use crate::{badge, button, tabs};

/// What a look is of, with all that it depends on besides the theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    Badge(badge::Kind),
    Button {
        kind: button::Kind,
        grouped: bool,
        selected: bool,
        /// Without a label.
        bare: bool,
    },
    ButtonGroup,
    Checkbox,
    CheckboxSquare,
    CheckboxMark,
    Close,
    Dialog,
    Divider,
    Field {
        invalid: bool,
    },
    Float,
    ListRow,
    Menu,
    MenuItem,
    MenuSeparator,
    MenuTitle,
    MeterTrack,
    Radio,
    RadioCircle,
    RadioDot,
    Segment,
    Segmented,
    SegmentedDress,
    Select,
    Slider,
    SplitLine,
    SwitchTrack,
    SwitchThumb {
        on: bool,
    },
    Table,
    TabsDress(tabs::Kind),
    TextArea {
        invalid: bool,
    },
    Tooltip,
}

struct Made {
    /// Weak, but enough that the theme can neither change in place nor leave its address to
    /// another.
    theme: Weak<Theme>,
    looks: HashMap<Part, Box<dyn Any>>,
}

thread_local! {
    static MADE: RefCell<Vec<Made>> = const { RefCell::new(Vec::new()) };
}

/// What `make` returns for `theme`, which it runs for only once. It is to depend on nothing but
/// that and `part`.
pub(crate) fn made<T: Clone + 'static>(
    theme: &Rc<Theme>,
    part: Part,
    make: impl FnOnce(&Theme) -> T,
) -> T {
    let is_of = |made: &Made| std::ptr::eq(made.theme.as_ptr(), Rc::as_ptr(theme));
    let before = MADE.with_borrow(|all| {
        let look = all.iter().find(|made| is_of(made))?.looks.get(&part)?;
        Some(look.downcast_ref::<T>().expect("of one type").clone())
    });
    before.unwrap_or_else(|| {
        let look = make(theme);
        MADE.with_borrow_mut(|all| {
            let at = all.iter().position(is_of).unwrap_or_else(|| {
                all.retain(|made| made.theme.strong_count() > 0);
                all.push(Made {
                    theme: Rc::downgrade(theme),
                    looks: HashMap::new(),
                });
                all.len() - 1
            });
            all[at].looks.insert(part, Box::new(look.clone()));
        });
        look
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use lorius_ui::{Style, style};

    use super::*;

    #[test]
    fn a_look_is_made_once_for_each_theme() {
        let times = Cell::new(0);
        let look = |theme: &Rc<Theme>| -> Style {
            made(theme, Part::Divider, |theme| {
                times.set(times.get() + 1);
                style().height(theme.gap)
            })
        };
        let mut theme = Rc::new(Theme::light());
        assert_eq!(look(&theme), look(&theme));
        assert_eq!(times.take(), 1);

        Rc::make_mut(&mut theme).gap = 20.0;
        assert_eq!(look(&theme), style().height(20.0));
        assert_eq!(times.take(), 1);

        let other = Rc::new(Theme::dark());
        assert_eq!(look(&other), style().height(other.gap));
        assert_eq!(look(&theme), style().height(20.0));
        assert_eq!(times.take(), 1);
    }

    #[test]
    fn looks_of_a_theme_that_is_gone_go() {
        let count = || MADE.with_borrow(Vec::len);
        for _ in 0..3 {
            made(&Rc::new(Theme::light()), Part::Divider, |_| style());
        }
        assert_eq!(count(), 1);
    }
}
