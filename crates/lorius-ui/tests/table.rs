/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Tables, in a window.

use std::rc::Rc;
use std::time::Duration;

use lorius_gfx::Rect;
use lorius_ui::automation::{TestApp, open};
use lorius_ui::*;

struct File {
    name: String,
    size: u32,
}

impl Keyed for File {
    type Key = String;

    fn key(&self) -> String {
        self.name.clone()
    }
}

type Files = Table<File, String, char>;
type Columns = fn() -> Vec<TableColumn<File, char>>;

#[derive(Clone)]
struct Page {
    count: State<u32>,
    states: State<Vec<ColumnState<char>>>,
    sort: State<Option<Sort<char>>>,
    chosen: State<Selection<String>>,
    log: State<String>,
    columns: Columns,
    dress: fn(Rc<Files>) -> Rc<Files>,
}

impl Component for Page {
    type State = NodeHandle;

    fn init(&self, cx: &mut InitCx) -> NodeHandle {
        cx.node_handle()
    }

    fn view(&self, handle: &NodeHandle, cx: &mut ViewCx) -> Element {
        let file = |i| File {
            name: format!("f{i}"),
            size: i * 7,
        };
        let files: Vec<File> = (0..cx.read(&self.count)).map(file).collect();
        let Page {
            states,
            sort,
            chosen,
            log,
            ..
        } = self.clone();
        let shown = table(files, &cx.read(&self.states), (self.columns)())
            .sorted(cx.read(&self.sort))
            .on_sort(move |by, _| sort.set(Some(by)))
            .on_columns_change(move |next, _| states.set(next))
            .on_select(&cx.read(&self.chosen), move |next, _| chosen.set(next))
            .on_open(move |name, _| log.update(|log| log.push_str(&name)))
            .column_menu(|items, _| {
                let lines = items.into_iter().map(|item| {
                    let checked = item.checked.unwrap().to_string();
                    row([])
                        .height(20.0)
                        .role("line")
                        .label(item.text.as_str())
                        .value(&checked)
                        .disabled(item.disabled)
                        .on_press(move |cx| item.choose(cx))
                });
                column([]).children(lines).width(100.0)
            })
            .rows(ListLayout::rows(20.0))
            .heading_style(style().height(24.0))
            .pinned_line(1.0, row([]).label("line"))
            .track(handle)
            .label("table");
        (self.dress)(shown)
    }
}

fn name(file: &File, _: &mut ViewCx) -> Element {
    text(&file.name)
}

fn size(file: &File, _: &mut ViewCx) -> Element {
    text(file.size.to_string())
}

fn kind(file: &File, _: &mut ViewCx) -> Element {
    row([])
        .size(10.0, 10.0)
        .label(&format!("kind of {}", file.name))
        .on_press(|_| {})
}

/// 120, 60 and 80 wide.
fn plain() -> Vec<TableColumn<File, char>> {
    vec![
        table_column('n', "Name", name)
            .width(120.0)
            .min(50.0)
            .sortable(),
        table_column('s', "Size", size)
            .width(60.0)
            .sortable_from(SortOrder::Descending)
            .hideable(),
        table_column('k', "Kind", kind).width(80.0).hideable(),
    ]
}

fn growing() -> Vec<TableColumn<File, char>> {
    let mut columns = plain();
    columns[0] = columns[0].clone().grow(1.0);
    columns
}

fn pinned() -> Vec<TableColumn<File, char>> {
    let mut columns = plain();
    columns[0] = columns[0].clone().pinned();
    columns
}

/// Of `count` rows, in a window `width` by 124, with room for 5 of them.
fn show(count: u32, width: f32, columns: Columns) -> (TestApp, Page) {
    show_as(count, width, columns, |table| table)
}

fn show_as(
    count: u32,
    width: f32,
    columns: Columns,
    dress: fn(Rc<Files>) -> Rc<Files>,
) -> (TestApp, Page) {
    let page = Page {
        count: state(count),
        states: state(Vec::new()),
        sort: state(None),
        chosen: state(Selection::multiple()),
        log: state(String::new()),
        columns,
        dress,
    };
    let mut app = open(page.clone(), width, 124.0);
    app.set_scrollbars(Scrollbars::Hidden);
    (app, page)
}

/// From where to where heading `title` goes.
#[track_caller]
fn heading(app: &mut TestApp, title: &str) -> (f32, f32) {
    let frame = app.find(&format!("column-header '{title}'")).frame();
    (frame.x, frame.x + frame.width)
}

#[track_caller]
fn cell(app: &mut TestApp, text: &str) -> (f32, f32) {
    let frame = app.find(&format!("cell '{text}'")).frame();
    (frame.x, frame.y)
}

fn widths(page: &Page) -> Vec<(char, f32)> {
    let states = page.states.get();
    states.iter().map(|state| (state.id, state.width)).collect()
}

fn state_of(id: char, width: f32) -> ColumnState<char> {
    ColumnState {
        id,
        width,
        hidden: false,
    }
}

#[test]
fn headings_and_cells_are_in_line() {
    let (mut app, _) = show(3, 400.0, plain);
    assert_eq!(heading(&mut app, "Name"), (0.0, 120.0));
    assert_eq!(heading(&mut app, "Size"), (120.0, 180.0));
    assert_eq!(heading(&mut app, "Kind"), (180.0, 260.0));
    assert_eq!(cell(&mut app, "f0"), (0.0, 24.0));
    assert_eq!(cell(&mut app, "7"), (120.0, 44.0));
    app.find("cell '7'").click();
    let row = app.find("row selected").frame();
    assert_eq!(row, Rect::new(0.0, 44.0, 400.0, 20.0));
}

#[test]
fn what_is_left_goes_to_columns_that_grow() {
    let (mut app, page) = show(3, 400.0, growing);
    assert_eq!(heading(&mut app, "Name"), (0.0, 260.0));
    assert_eq!(heading(&mut app, "Kind"), (320.0, 400.0));
    app.resize(200.0, 124.0);
    assert_eq!(heading(&mut app, "Name"), (0.0, 120.0));
    page.states.set(vec![state_of('n', 130.0)]);
    app.resize(400.0, 124.0);
    assert_eq!(heading(&mut app, "Name"), (0.0, 130.0));
}

#[test]
fn it_scrolls_across_with_its_header_and_down_below_it() {
    let (mut app, _) = show(50, 200.0, plain);
    app.find("'table'").scroll(40.0, 0.0);
    app.find("'table'").scroll(0.0, 30.0);
    assert_eq!(heading(&mut app, "Size"), (80.0, 140.0));
    assert_eq!(app.find("column-header 'Size'").frame().y, 0.0);
    assert_eq!(cell(&mut app, "35"), (80.0, 94.0));
    app.find("'table'").scroll(500.0, 0.0);
    assert_eq!(heading(&mut app, "Kind"), (120.0, 200.0));
    app.find("cell '35'").click();
    let row = app.find("row selected").frame();
    assert_eq!((row.x, row.width), (0.0, 200.0));
    assert_eq!(heading(&mut app, "Kind"), (120.0, 200.0));
    // The row that starts at 14 shows from the end of the header on.
    app.find("column-header 'Size'").click();
    app.find("cell '7'").click();
    assert_eq!(app.find("row selected").frame().y, 24.0);
}

#[test]
fn keys_bring_rows_out_from_below_the_header() {
    let (mut app, page) = show(50, 200.0, plain);
    app.find("cell 'f0'").click();
    app.find("'table'").scroll(60.0, 0.0);
    app.key("end");
    assert_eq!(app.find("row focused").frame().y, 104.0);
    app.key("pageup");
    app.key("pageup");
    assert_eq!(app.find("row focused").frame().y, 24.0);
    app.key("home");
    assert_eq!(app.find("row focused").frame().y, 24.0);
    assert_eq!(heading(&mut app, "Size"), (60.0, 120.0));
    app.key("enter");
    assert_eq!(page.log.get(), "f0");
}

#[test]
fn pinned_columns_stay_and_cover_the_others() {
    let (mut app, _) = show(3, 220.0, pinned);
    assert_eq!(app.count("'line'"), 0);
    app.find("'table'").scroll(30.0, 0.0);
    assert_eq!(heading(&mut app, "Name"), (0.0, 120.0));
    assert_eq!(heading(&mut app, "Size"), (90.0, 150.0));
    assert_eq!(cell(&mut app, "f1"), (0.0, 44.0));
    assert_eq!(cell(&mut app, "7"), (90.0, 44.0));
    let line = app.find("'line'").frame();
    assert_eq!(line, Rect::new(119.0, 0.0, 1.0, 124.0));
}

#[test]
fn pinned_columns_scroll_where_they_leave_no_room() {
    let (mut app, _) = show(3, 220.0, pinned);
    app.resize(160.0, 124.0);
    app.find("'table'").scroll(30.0, 0.0);
    assert_eq!(heading(&mut app, "Name"), (-30.0, 90.0));
    assert_eq!(heading(&mut app, "Size"), (90.0, 150.0));
    assert_eq!(app.count("'line'"), 0);
    app.resize(220.0, 124.0);
    assert_eq!(heading(&mut app, "Name"), (0.0, 120.0));
}

#[test]
fn what_is_in_a_cell_comes_out_from_below_pinned_columns() {
    let (mut app, _) = show(3, 185.0, pinned);
    app.find("cell 'f0'").click();
    assert_eq!(heading(&mut app, "Size").0, 120.0);
    app.key("tab");
    assert_eq!(app.find("focused").name(), "kind of f0");
    assert_eq!(app.find("focused").frame().x, 175.0);
    app.find("'table'").scroll(500.0, 0.0);
    assert_eq!(heading(&mut app, "Kind"), (105.0, 185.0));
    app.find("cell 'f1'").click();
    assert_eq!(heading(&mut app, "Kind"), (105.0, 185.0));
    app.key("tab");
    assert_eq!(app.find("focused").frame().x, 120.0);
}

#[test]
fn headings_turn_the_order_around() {
    let by = |column, order| Some(Sort { column, order });
    let (mut app, page) = show(3, 400.0, plain);
    app.find("column-header 'Name'").click();
    assert_eq!(page.sort.get(), by('n', SortOrder::Ascending));
    let shown = app.find("column-header 'Name'").value();
    assert_eq!(shown.as_deref(), Some("ascending"));
    app.find("column-header 'Name'").click();
    assert_eq!(page.sort.get(), by('n', SortOrder::Descending));
    app.find("column-header 'Name'").click();
    assert_eq!(page.sort.get(), by('n', SortOrder::Ascending));
    app.find("column-header 'Size'").click();
    assert_eq!(page.sort.get(), by('s', SortOrder::Descending));
    app.find("column-header 'Kind'").click();
    assert_eq!(page.sort.get(), by('s', SortOrder::Descending));
    app.key("tab");
    assert_eq!(app.find("focused").name(), "Name");
    app.key("space");
    assert_eq!(page.sort.get(), by('n', SortOrder::Ascending));
}

#[test]
fn the_end_of_a_heading_sizes_only_that_column() {
    let (mut app, page) = show(3, 400.0, plain);
    app.find("splitter 'Name'").hover();
    assert_eq!(app.cursor(), Cursor::ResizeColumn);
    app.find("splitter 'Name'").drag(25.0, 0.0);
    assert_eq!(widths(&page), [('n', 145.0), ('s', 60.0), ('k', 80.0)]);
    assert_eq!(heading(&mut app, "Size"), (145.0, 205.0));
    app.find("splitter 'Name'").drag(-300.0, 0.0);
    assert_eq!(heading(&mut app, "Name"), (0.0, 50.0));
    app.find("splitter 'Name'").double_click();
    assert_eq!(heading(&mut app, "Name"), (0.0, 120.0));
    app.find("splitter 'Name'").cancelled_swipe(40.0, 0.0);
    assert_eq!(heading(&mut app, "Name"), (0.0, 120.0));
    assert_eq!(page.sort.get(), None);
}

#[test]
fn columns_that_grew_stay_as_another_is_sized() {
    let (mut app, page) = show(3, 400.0, growing);
    app.find("splitter 'Size'").drag(-20.0, 0.0);
    assert_eq!(widths(&page), [('n', 260.0), ('s', 40.0), ('k', 80.0)]);
    assert_eq!(heading(&mut app, "Kind"), (300.0, 380.0));
    app.find("splitter 'Name'").double_click();
    assert_eq!(heading(&mut app, "Name"), (0.0, 280.0));
}

#[test]
fn the_last_column_follows_the_pointer_at_the_end() {
    let (mut app, page) = show(3, 200.0, plain);
    app.find("'table'").scroll(60.0, 0.0);
    app.find("splitter 'Kind'").drag(-30.0, 0.0);
    assert_eq!(widths(&page)[2], ('k', 50.0));
    assert_eq!(heading(&mut app, "Kind"), (150.0, 200.0));
}

#[test]
fn a_dragged_heading_moves_its_column() {
    let order = |page: &Page| -> String { widths(page).iter().map(|(id, _)| id).collect() };
    let (mut app, page) = show(3, 400.0, plain);
    app.find("column-header 'Kind'").drag(-110.0, 0.0);
    assert_eq!(order(&page), "nks");
    assert_eq!(heading(&mut app, "Kind"), (120.0, 200.0));
    assert_eq!(cell(&mut app, "7").0, 200.0);
    app.find("column-header 'Name'").drag(180.0, 0.0);
    assert_eq!(order(&page), "ksn");
    app.find("column-header 'Name'").drag(-10.0, 0.0);
    assert_eq!(order(&page), "ksn");
    assert_eq!(page.sort.get(), None);

    let (mut app, page) = show(3, 400.0, pinned);
    app.find("column-header 'Kind'").drag(-200.0, 0.0);
    assert_eq!(order(&page), "");
    app.find("column-header 'Kind'").drag(-85.0, 0.0);
    assert_eq!(order(&page), "nks");
}

#[test]
fn columns_are_hidden_from_a_menu() {
    let (mut app, page) = show(3, 400.0, plain);
    app.find("column-header 'Name'").secondary_click();
    assert_eq!(app.count("line 'Name'"), 0);
    assert_eq!(app.find("line 'Size'").value().as_deref(), Some("true"));
    app.find("line 'Size'").click();
    assert_eq!(app.count("column-header 'Size'"), 0);
    assert_eq!(app.count("cell '7'"), 0);
    assert_eq!(heading(&mut app, "Kind"), (120.0, 200.0));
    assert!(page.states.get()[1].hidden);
    app.find("column-header 'Kind'").secondary_click();
    app.find("line 'Size'").click();
    assert_eq!(heading(&mut app, "Size"), (120.0, 180.0));

    let hidden = |id| ColumnState {
        hidden: true,
        ..state_of(id, 90.0)
    };
    page.states.set(vec![hidden('n'), hidden('s'), hidden('k')]);
    app.advance(Duration::ZERO);
    assert_eq!(heading(&mut app, "Name"), (0.0, 90.0));
    assert_eq!(app.count("column-header"), 1);
}

#[test]
fn the_last_column_that_shows_is_not_hidden() {
    let (mut app, page) = show(3, 400.0, || plain().split_off(1));
    app.find("column-header 'Kind'").secondary_click();
    app.find("line 'Size'").click();
    app.find("column-header 'Kind'").secondary_click();
    assert!(app.find("line 'Kind'").is("disabled"));
    assert!(!page.states.get()[1].hidden);
}

#[test]
fn states_without_a_column_do_nothing() {
    let (mut app, page) = show(3, 400.0, plain);
    let states = ['x', 'k', 'k', 'n'].map(|id| state_of(id, 70.0));
    page.states.set(states.into());
    app.advance(Duration::ZERO);
    assert_eq!(heading(&mut app, "Kind"), (0.0, 70.0));
    assert_eq!(heading(&mut app, "Name"), (70.0, 140.0));
    assert_eq!(heading(&mut app, "Size"), (140.0, 200.0));
}

#[test]
fn rows_are_as_high_as_their_highest_cell() {
    let (mut app, _) = show_as(
        3,
        400.0,
        || {
            let tall = |file: &File, _: &mut ViewCx| {
                let height = if file.size == 7 { 50.0 } else { 15.0 };
                row([]).size(10.0, height)
            };
            let mut columns = plain();
            columns.push(table_column('t', "Tall", tall));
            columns
        },
        |table| table.rows(ListLayout::fitted_rows().gap(2.0)),
    );
    app.find("cell 'f1'").click();
    assert_eq!(app.find("row selected").frame().height, 50.0);
}

#[test]
fn headings_go_on_above_the_bar_in_line_with_the_cells() {
    let (mut app, _) = show(50, 300.0, || {
        let mut columns = growing();
        columns[2] = columns[2].clone().justify(Justify::End);
        columns
    });
    app.set_scrollbars(Scrollbars::Always);
    assert_eq!(app.find("header").frame(), Rect::new(0.0, 0.0, 300.0, 24.0));
    let kind = app.find("column-header 'Kind'").frame();
    assert_eq!((kind.x, kind.width), (208.0, 80.0));
    let end = app.find("'kind of f0'").frame();
    assert_eq!(end.x + end.width, 288.0);
}

struct Within(Page);

impl Component for Within {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        let table = row([component(self.0.clone()).grow(1.0)]).height(200.0);
        let content = column([row([]).height(50.0), table, row([]).height(50.0)]);
        scroll(Direction::Column, content).label("around")
    }
}

#[test]
fn a_press_on_a_heading_leaves_what_scrolls_around_the_table() {
    let (_, page) = show(50, 260.0, plain);
    let sort = page.sort.clone();
    let mut app = open(Within(page), 260.0, 120.0);
    let start = app.find("table").frame().y;
    assert_eq!(start, 50.0);
    app.find("column-header 'Name'").click();
    assert!(sort.get().is_some());
    assert_eq!(app.find("table").frame().y, start);
}
