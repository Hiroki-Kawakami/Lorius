# lorius-ui

Elements, state, layout, text, input and windows for desktop apps. It has no buttons or themes of its own: it has what they are made of, and [lorius-kit](kit.md) makes them. It runs on macOS 15 or later and on Windows 10 22H2 or later.

```rust
use lorius::*;

struct Counter {
    step: i32,
}

impl Component for Counter {
    type State = State<i32>;

    fn init(&self, _: &mut InitCx) -> State<i32> {
        state(0)
    }

    fn view(&self, count: &State<i32>, cx: &mut ViewCx) -> Element {
        let (value, count, step) = (cx.read(count), count.clone(), self.step);
        row([
            text(value.to_string()).grow(1.0),
            row([text("Add")]).on_press(move |_| count.update(|n| *n += step)),
        ])
        .gap(8.0)
        .padding(16.0)
        .safe_area()
    }
}

fn main() -> lorius::gfx::Result<()> {
    run(|app| app.open(window("Counter", Counter { step: 1 }).size(480.0, 320.0)))
}
```

`cargo run -p gallery` shows most of what there is.

## Components and state

- A component's fields are what its parent gives it. Its `State` is made once by `init` and kept for as long as the component stays in its place.
- `view` runs again when a `State` it `read` changes, and when the parent places the component again, unless `same` says that nothing differs. A state that is only `get` is not followed.
- Among siblings, elements are matched with those of the last view by position, or by `key`, and only with one of the same type: a `switch` never goes on as a `meter`, even with the same `key`. What is matched keeps its state, focus and scroll position, and its transitions start from how it showed. `empty()` holds the place of something not shown.
- Where all of the content is exchanged, such as with a tab, give it a `key` for what it shows. Else a part of the new content that is of the same type and in the same place as one before, such as a `row` or a `switch`, goes on as that one.
- An `Element` only says what is to be there. A component can keep one that its parent gives it in a field, and place it with `clone` each time its `view` runs:

  ```rust
  struct Panel {
      content: Element,
  }

  // In `view`:
  column([header(open), self.content.clone()])
  ```

  A clone is cheap, as it shares what it holds. The same element can be in several places, with a state of its own in each. What is set on a clone, such as a `key`, leaves the others as they are.

  What is placed again where it was, with nothing set on the clone, is not built again, nor do the views of components in it run. This keeps a view cheap that runs often around much content, such as while the user drags the edge of a panel. It is built again when something it read or found while it was built changes.
- `provide` and `find` hand a value, such as a theme, to every component below. `find` gives it in an `Rc`, so a large one is not copied. What found a value follows it when another is provided, also below a component that is the `same`.
- `cx.window()` holds states of the window: its `size` in points, the `scale` of the display in pixels for each point, whether it is light or dark, and more. In a dialog they are those of the window it belongs to. A view that reads the size runs with every step as the user resizes the window.
- `InitCx::inbox` returns a `Sender` for other threads. `InitCx::interval` runs something in regular time. Both run before a frame.
- `State::from_source` makes a state of a value kept elsewhere, by implementing `Source`.

## Elements

| Element | What it is |
|---|---|
| `row`, `column`, `spacer` | children in a line, or with `wrap` in [several](#lines-that-wrap) |
| `stack` | children [over one another](#stacks) |
| `grid` | cells in [rows and columns](#grids) |
| `text` | wraps; `max_lines` ends it with "…". [Parts of it](#text-with-parts-that-look-different) can look different |
| `text_input` | a line of text to edit |
| `text_area` | many lines of text to edit |
| `icon` | an `Icon`: a character of a font made of pictures, in the color of text. It is a square a little larger than the text, unless a size is set |
| `image` | [a picture](#images) from a file or from memory |
| `canvas` | a box to draw in with a `Painter` |
| `surface` | [what others draw on the GPU](#surfaces), frame by frame |
| `scroll` | scrolls one element |
| `collection` | scrolls [many items](#collections), building only those near the view |
| `table` | many items as rows, with [columns](#tables) below headings |
| `popover`, `popover_at` | over the window |
| `split` | [regions](#splits) with lines between them that can be moved |
| `transformed` | one element, [scaled and turned](#scaled-and-turned) |
| `sized` | what is made for [the room it has](#made-for-a-size) |
| `arranged` | children placed by an `Arrange` of one's own |
| `title_bar` | stands for the title bar of a window |
| `component` | another component |
| `empty` | nothing |

`ElementExt` holds what can be set on any of them, `PaintExt` how a box looks, and `InteractExt` what it responds to. A component library makes its parts by implementing `Widget`, for types that are `Clone`: what a view sets on such a part goes to the element it is built of, and wins over what that sets itself. The part is given in an `Rc`, and `build` runs each time it is placed.

A `Style` holds what `PaintExt` and the layout methods of `ElementExt` set, under the same names, to give to any element with `style`:

```rust
let pill = style().radius(16.0).padding_xy(14.0, 0.0);
row([...]).style(pill)
```

The order of calls matters only where two set the same thing: the later wins.

`when` changes the look while a condition holds:

```rust
.when(Condition::HOVERED, |v| v.background(hover).border(1.0, line))
```

`v` starts with nothing set. The closure runs at once and only its result is kept, so a change of condition runs no view. `FOCUS_VISIBLE` is the focus moved by the keyboard, the one to show a ring for, and `FOCUS_WITHIN` holds for everything around the focus too, as `HOVER_WITHIN` does around what is hovered.

Where several conditions hold, all of them show. Where they set the same thing, such as the background, the strongest wins, in whatever order they were written. From the weakest: `HOVER_WITHIN`, `HOVERED`, `SELECTED`, `INACTIVE`, `OPEN`, `PRESSED`, `FOCUS_WITHIN`, `FOCUSED`, `FOCUS_VISIBLE`, `DISABLED`. `INACTIVE` holds with `SELECTED` on an item of a collection while the focus is elsewhere. `OPEN` holds while a menu or a drop-down of the element shows. Joined ones, such as `SELECTED | HOVERED`, hold when all do and win over each of them alone.

With `state_source` and `inherit_state`, a part follows the condition of what it is in, and leaves the pointer to that.

`clip` keeps what an element holds inside its border and rounded corners.

`Flex::mark` lays an element over one of the children of a row or column, such as the line under the one chosen.

### Text with parts that look different

`rich_text` joins pieces into one text. It is a value, not an element, and goes wherever a string does that an element shows:

```rust
let question = rich_text([
    span("Delete "),
    span(&file.name).family(Family::SystemMono).weight(600),
    span("?"),
]);
text(question.clone()).max_lines(1)
item(question)
```

- A `span` can have a `foreground`, a `background`, a `weight`, a `family`, an `underline` and a `strikethrough`. What it does not set is as in the rest of the text, also while that changes, such as under the pointer. The size is the same in all of a text.
- It is one text: it wraps as a whole, is selected and copied as one, and names what it is in without its looks. An "…" looks as what is before it.
- A `background` is as high as the line, behind the color of what is selected.
- Other colors and lines only draw the text again; another weight or family lays it out again.
- `Text::without_colors` leaves out the colors of the parts, for a text that shows that it is disabled.

Elements take such text as `impl IntoText` and hold it as `SharedText`, of which clones are cheap. That is any `TextContent`: a string, a `RichText`, or a type of the app that implements it to tell its own string and spans:

```rust
impl TextContent for LogLine {
    fn as_str(&self) -> &str {
        &self.text
    }

    fn spans(&self) -> &[TextSpan] {
        &self.spans
    }
}
```

What is edited in a field, a `label`, a `value` and what the system draws, such as the titles of windows, are plain strings. A menu bar that the system shows leaves out the looks.

### Motion

`animate` has an element move. What it is given says when:

```rust
let motion = Motion::new(Duration::from_millis(150));
row([...])
    .animate(transition(Animated::COLOR, motion))
    .animate(appear(motion, |f| f.opacity(0.0).scale(0.96)))
    .animate(disappear(motion, |f| f.opacity(0.0)))
row([]).animate(
    keyframes(Duration::from_secs(1))
        .at(0.0, |f| f.travel(0.0, 0.0))
        .at(1.0, |f| f.travel(1.0, 0.0))
        .alternate(),
)
```

- `transition` is for a new look, be it from a view or a condition. It is of `COLOR`, `POSITION` or `SIZE`, or several joined with `|`. It starts from what shows, also amid another one.
- `appear` is for what a view newly places: it comes out of the look the closure sets. It goes back into it, unless `disappear` sets another. Among siblings of a kind, `key` tells which one is new. Nothing appears with its window, nor an item of a collection that scrolls into view.
- `keyframes` repeat for as long as the element shows. `travel` is a share of the room there is, `offset` is in points.

Different ones go together. Of two of a kind, the later wins, for transitions by what they are of. A `Style` holds them too.

In `when`, a transition is for the way into that condition. This has the pointer show at once, and fade as it leaves:

```rust
.animate(transition(Animated::COLOR, motion))
.when(Condition::HOVERED, |v| {
    v.background(hover).animate(transition(Animated::COLOR, Motion::NONE))
})
```

All of it changes only the picture. Layout, the focus and the pointer are at the end from the start. What disappears is gone at once for all but the eye: it takes neither room nor input.

A value given to `provide` that differs from the last one, such as another theme, shows at once. So does a switch between light and dark.

`cx.window().reduced_motion` tells whether the user asks the system for less motion. Nothing heeds it by itself: a view reads it, as it does `appearance`, and decides what to leave out.

```rust
let reduced = cx.window().reduced_motion;
let motion = if cx.read(&reduced) { Motion::NONE } else { motion };
```

What draws something else each time, such as a graph that runs, is for `canvas`.

## Collections

A collection takes the data, a layout and a function that makes the element of one item:

```rust
impl Keyed for Device {
    type Key = u32;

    fn key(&self) -> u32 {
        self.id
    }
}

let chosen = s.chosen.clone();
collection(cx.read(&s.devices), ListLayout::rows(22.0), |device, _| text(&device.name))
    .on_select(&cx.read(&s.chosen), move |next, _| chosen.set(next))
    .on_open(|id, cx| show_device(id, cx))
```

The key says which item is which. By it, an item keeps its state, focus and selection when others come, go or change places. No two may have the same; a message tells if they do. The data is one of:

- a `Vec<T>`, `Rc<[T]>` or `Rc<Vec<T>>` of something `Keyed`. An `Rc` spares copying a long list with each view.
- `keyed(files, |file| file.path.clone())`, for what is not `Keyed` by itself
- a range such as `0..10_000`, for items that are only numbers. They are told apart by position and cannot be selected or opened. With `keyed(0..10_000, |i| *i)` the number is the key.

The layout is one of these, or a `CollectionLayout` of your own:

| Layout | Items |
|---|---|
| `ListLayout::rows(h)`, `columns(w)` | items of one length |
| `ListLayout::fitted_rows()`, `fitted_columns()` | each item as long as what is in it |
| `GridLayout::cells(min_width, \|width\| height)` | cells in rows of one height |
| `GridLayout::fitted_cells(min_width)` | cells in rows, each row as high as its highest cell, which the others fill |

The fitted ones measure only the items near the view. The others count as long as the measured ones on average, so the scroll bar is about right at first and gets exact as items show. `rows` and `cells` are a little cheaper.

`header` places an element before the items that stays at the top as they scroll up and down, and goes along sideways. The vertical bar starts below it. Where that takes room beside the items, the header reaches over it, with what is in the header still in line with the items. No item that is scrolled to ends up behind it.

### What stays in view

As items come and go, what shows stays where it is. At the start, the collection stays at the start instead, so what comes there shows. This goes by the keys: in a range, nothing tells where items came. After a change of the order, the collection stays as far scrolled as it was.

With `follow_end`, for a log or a chat, the end shows first. The collection stays at the end while items come or the last one grows, until the user scrolls away from it. Back at the end, it does so again.

```rust
collection(cx.read(&s.lines), ListLayout::fitted_rows(), |line, _| text(&line.text)).follow_end()
```

### Selecting

A `Selection` holds the keys of what is selected: at most one with `Selection::single()`, any number with `Selection::multiple()`. The app keeps it and changes it as it likes. `on_select` tells the one that the user asks for, and only what the user does. Keys stay in it when their items are gone from the data, such as by a filter; `retain` takes them out.

Items look selected by `Condition::SELECTED`, which the collection sets.

| Input | What it does |
|---|---|
| click, tap | selects only that item. Beside the items, it selects none |
| `mod` and a click | adds the item or takes it away |
| Shift and a click, Shift and up or down | selects from where the last selection began to there |
| up, down, Home, End, Page Up, Page Down | go to an item and select only it |
| `mod-a` | selects all |
| secondary button, long press | selects the item first, unless it is selected already |
| Enter, double click | `on_open` |

With `single`, a click selects only that item whatever is held, and `mod-a` does nothing.

A selection changed by the app neither scrolls nor moves the focus. The next time the focus comes to the collection, it starts at the item that was added last. To show an item, [scroll there](#scrolling-from-the-app) with `ScrollTarget::key(&id)`.

## Tables

`table` shows the items of a [collection](#collections) as rows with a cell in each column, below headings, without a look of its own:

```rust
table(cx.read(&s.files), &cx.read(&s.columns), [
    table_column("name", "Name", |file: &File, _| text(&file.name))
        .width(200.0)
        .grow(1.0)
        .pinned()
        .sortable(),
    table_column("size", "Size", |file: &File, _| text(file.size()))
        .justify(Justify::End)
        .sortable_from(SortOrder::Descending)
        .hideable(),
])
.rows(ListLayout::rows(22.0))
.sorted(cx.read(&s.sort))
.on_sort(move |by, _| sort.set(by))
.on_columns_change(move |to, _| columns.set(to))
.on_select(&cx.read(&s.chosen), move |next, _| chosen.set(next))
```

The data, the keys and [selecting](#selecting) are those of a collection. Whole rows are selected, not cells. `rows` takes a `ListLayout`; unless set, each row is as high as its highest cell.

The app keeps a `ColumnState` for each column: its ID, its width and whether it is hidden. Their order is that of the columns. `on_columns_change` tells those of all, and without it the user cannot change any. Columns that have no state come last, at their own `width`, so the app can start with none. States of columns that are no more are ignored.

- Dragging the end of a heading sizes that column, down to its `min`, and moves the ones after it. A double click brings back its `width`.
- `grow` shares out the room that is left, among the columns that are at their own `width`. Once the user sizes one, all that show keep the widths they have. Where there is too little room, the table scrolls sideways.
- Dragging a heading moves the column. `drop_line` takes the element that shows where it would go.
- A press on a heading that is `sortable` asks to sort by it, and another for the opposite order. `sortable_from` says which comes first. The app sorts the data, and tells with `sorted` what the heading shows.
- `column_menu` makes the menu that a click of the secondary button on the headings opens, out of an item for each column that is `hideable`. Others always show, whatever their state says. The last column that shows cannot be hidden.
- Columns that are `pinned` come first and stay as the others scroll sideways. They are moved only among themselves. Where they would leave hardly any room for the others, all scroll until there is more.
- A row is as wide as the table shows, however far it is scrolled. Padding goes on `heading_style` and `cell_style`: on `header_style` or `row_style`, it would put cells out of line with their headings.

The roles are `table`, `header`, `column-header`, `row` and `cell`, and `splitter` for the ends of headings, named by the column. The value of a heading is `ascending` or `descending` while the rows are sorted by it.

## Tabs

`tab_strip` puts elements side by side as tabs, without a look of its own:

```rust
let tabs = files.iter().map(|file| {
    strip_tab(file.id, row([text(&file.name)]).when(Condition::SELECTED, chosen))
        .on_close(close(file.id))
});
tab_strip(cx.read(&s.active), tabs)
    .on_change(move |id, _| active.set(id))
    .on_reorder(move |id, before, _| put(id, before))
    .after([add_button])
```

Each tab stands for an ID, and the IDs of all are of one type. What a tab stands for is shown by the app, which keeps the order and what is open too: the handlers only tell what the user asks for.

- A tab is chosen as the button goes down on it, or with a tap. The middle button runs its `on_close`.
- All tabs take the focus once, and the arrow keys, Home and End choose among them.
- Where they lack room, tabs with a `min_width` shrink to that, and then all scroll, also with a wheel that turns up and down. The one chosen comes into view when that changes.
- `leading`, `after` and `trailing` place elements before the tabs, right after them and at the end. Those do not scroll.
- `mark` lays an element over the active tab, as `Flex::mark` does.
- With `on_reorder`, a tab can be dragged. A copy of it follows the pointer, and it goes to where it is let go. Near an end of the tabs, they scroll. Escape gives up. A finger scrolls the tabs, unless it holds one first.
- The tabs are the [slots](#between-which) of the strip. A `drop_effect` on it shows where a dragged tab would go, and an `on_drop` takes what comes from elsewhere, such as a tab of another strip. A `draggable` on a tab says what it is there; `on_reorder` does not need one.

The actions `NextTab` and `PreviousTab` are for going through tabs while the focus is elsewhere. An element around both the tabs and what they stand for handles them. They are bound to `ctrl-tab` and `ctrl-shift-tab`, and to `mod-}` and `mod-{` on macOS and `ctrl-pagedown` and `ctrl-pageup` elsewhere.

## Layout

Sizes are in points. Lines work as in CSS flexbox, with these differences:

- Nothing shrinks but text, unless `shrink` says so.
- `align` is `Stretch` unless set.
- `absolute` places an element over the content box of its parent.

`align` and `gap` set both directions at once, and a line takes the one it needs. `align_xy`, `align_self_xy` and `gap_xy` set them apart, which matters where children go in both.

An `Arrange` measures its children and places them by itself.

### Lines that wrap

```rust
row([]).children(tags).wrap().gap_xy(6.0, 4.0)
```

- A child that has no room left as large as it wants to be starts another line. `column` wraps too, where its height is limited.
- `grow`, `shrink`, `align` and `justify` work in each line, which is as high as the highest child in it.
- What wraps has a `shrink` of 1, so that it gives way in a row around it.
- `safe_area` in a child does nothing, as the sizes decide which are at an edge. Set it on the line.

### Baselines

```rust
row([text("12").text_style(large), text("ms")]).align(Align::Baseline)
```

`Align::Baseline` puts the first lines of text on one line, whatever their size. In a button or a field, and in boxes within boxes, it is the first text inside that counts. What has no text, such as a picture or an icon, stands on the line; `align_self(Align::Center)` puts it in the middle instead. It works in a `row` and in a row of a `grid`. Elsewhere it is as `Start`.

### Stacks

```rust
stack([picture, caption.align_self_xy(Align::Start, Align::End)])
```

A `stack` is as large as the largest child, and the last child is in front. Each fills the stack unless `align` says otherwise. One that is `absolute` does not count for the size. Clicks reach what is behind where nothing in front takes them.

### Grids

```rust
grid([
    grid_row([text("Name"), name_field]),
    grid_row([text("Notes"), notes_field]).track(GridTrack::share(1.0)),
    grid_row([hint.column_span(2)]),
])
.columns([GridTrack::fitted().align(Align::End), GridTrack::share(1.0)])
.gap_xy(12.0, 8.0)
```

A `GridTrack` says how wide a column is, or how high a row:

| Track | Size |
|---|---|
| `fitted()` | as large as the largest cell in it, where nothing else is said |
| `fixed(80.0)` | that many points |
| `share(1.0)` | a share of the room the others leave, by weight |

- `min` and `max` limit each. `align` is where its cells go: across for a column, down for a row. That of a column is not for cells across several. `align_self` of a cell wins over that, and that over `align` of the grid.
- There are as many columns as the longest row has cells, or as `columns` has tracks if those are more.
- `column_span` and `row_span` have a cell go across several. Cells of the rows below go around it. What it needs beyond the tracks it is in goes to those that share, or else evenly to the fitted ones.
- `empty` takes a place, so that the cells after it stay in their columns.
- Where there is too little width, columns that share get narrower first, down to their `min`, then fitted ones in which every cell shrinks, as text does. Fitted rows stay as high as they are.
- A grid as large as it wants to be has no room left to share. Its shares then keep to their weights, each at least as large as its cells.
- `GridRow::key` keeps the state of the cells of a row where rows come and go. `rows` adds rows made from data, and `cells` cells.

### Scaled and turned

`transformed` shows an element scaled and then turned, and takes the room that this fills:

```rust
transformed(label).rotate(90.0)
transformed(preview).scale(0.5)
transformed(photo).scale_xy(-1.0, 1.0)
```

- `rotate` is in degrees, clockwise. A negative scale mirrors.
- What is set on the element inside counts before it is scaled and turned; what is set on `transformed` counts after, so its `width` is that on the screen and its background does not turn.
- Turned by quarters, the element inside has the room of the box as seen from inside: at 90 degrees its width is the height of the box, and at half the scale it has twice the room. Text wraps to that, and the element fills it.
- At other angles there is no such room. The element is as large as it wants to be, in the middle of the box around its corners.
- Clicks, drags, scrolling and selecting text work where and in the direction they show. `on_drag` and gesture recognizers get positions and distances as seen from inside the element; the position of a `Click` is in the window, as everywhere. Menus and popovers open beside where their anchor shows, upright and at their own scale.
- What is drawn is as sharp as without it when turned by quarters, at any scale that is the same in both directions. Otherwise it is filtered.
- `safe_area` works turned by quarters, on the side that reaches the edge. At other angles nothing inside is padded.
- A change shows at once. To have only the look of an element move, and not its place, see [Motion](#motion).

`fit` scales the element to the box instead, whatever size that comes to have:

```rust
transformed(preview.size(1280.0, 800.0)).fit(Fit::Contain)
transformed(label).rotate(90.0).fit(Fit::ScaleDown).anchor(0.0, 0.0)
```

- `Fit::Contain` shows all of it as large as fits, and `Fit::ScaleDown` does so without making it larger. `Fit::Cover` fills the box and `Fit::Natural` leaves the scale alone; both cut off what goes beyond. `Fit::Stretch` takes the shape of the box, and at angles other than quarters is as `Fit::Contain`.
- `anchor` tells where in the box it lies, or which part shows: from 0 at the left and the top to 1 at the right and the bottom. Without it, that is the middle.
- The element is laid out as large as it wants to be, whatever the box, so text does not wrap unless it has a `width`. `safe_area` in it does nothing.
- `scale` and `rotate` count first, and what they make of it is fitted. With `Fit::Contain` and `Fit::Cover` the same scale in both directions makes no difference to what shows; a mirrored or stretched shape stays.
- Without a size, the box is as large as the element after `scale` and `rotate`, or smaller in the same shape where there is less room. Set the width or the height alone and the other follows. It stretches as other boxes do, and shrinks in a row or column unless `shrink` says otherwise.

### Made for a size

`sized` makes its content for the room it has in the window, which it gives to a function:

```rust
sized(SizedBy::SIZE, |size, cx| {
    if size.width < 600.0 {
        column([list(cx), detail(cx)])
    } else {
        row([list(cx), detail(cx)])
    }
})
.grow(1.0)

scroll(Direction::Column, sized(SizedBy::WIDTH, |width, cx| {
    let columns = (width / 240.0).max(1.0) as usize;
    cards(columns, cx)
}))
```

| | gives | without a size of its own |
|---|---|---|
| `SizedBy::SIZE` | the `Size` | both ways |
| `SizedBy::WIDTH` | the width | across; it is as high as its content |
| `SizedBy::HEIGHT` | the height | down; it is as wide as its content |

- Where it has no size of its own, set one or have it grow or stretch, as for a `canvas`. While that leaves it no room, the function does not run and nothing shows. The size is without the padding of the box, which the content fills.
- In what scrolls down, heights come from the content, so use `SizedBy::WIDTH` there, and `SizedBy::HEIGHT` in what scrolls across.
- Widths are found before heights. With `SizedBy::HEIGHT`, a row as wide as its content leaves room for it only where the height is known before: set, or filling something of a set height. As high as the largest of the row is too late.
- The function runs in layout, so the first frame has the right content. It runs when the size changes, so for each frame while a window is resized, and with each view that places the box. A change of what it [reads](#components-and-state) runs that view again; put what is much to make in a `component`.
- Elements keep their state as when a view runs again: where the same kind is at the same place, or by `key` among those beside it. A `row` and a `column` are of the same kind. What is in another kind of box for another size starts anew, so keep what is to stay in a `State` outside.
- What comes and goes only because of the size does so at once, without its [`appear` and `disappear`](#motion).
- Where scrollbars take room, content that fits only beside one and not without can be made twice in a layout, and lose its state each time. Have what it is made of not change much with a few points.

For the size of the whole window, there is `cx.window().size`.

### Splits

`split` puts regions side by side, or one below the other, with lines between them that the user can move:

```rust
split(Direction::Row, cx.read(&s.panes), [
    pane(sidebar)
        .min(160.0)
        .max(400.0)
        .grow(0.0)
        .shrink(0.0)
        .reset_to(240.0)
        .when_collapsed(icon_strip),
    pane(page).min(320.0),
])
.line(1.0, line)
.on_change(move |to, _| panes.set(to.to_vec()))
```

The app keeps a `PaneState` for each pane, in the same order: its size and whether it is closed. `on_change` tells those of all panes at once. A split takes the room it is given, so in a row or column it wants to `grow`.

- The sizes are in points, and the panes grow or shrink from them to fill the split. The states stay as they are meanwhile, so a window made small and large again looks as before.
- `grow` and `shrink` are weights as in flexbox, but both count times the size, so panes with the same weight keep their ratio. Both are 1 unless set. A sidebar that keeps its size has 0 for both. For halves, start with 1 and 1.
- Where nothing grows, the last pane fills the room. Where all that shrink are at their `min`, the others shrink too.
- A pane at its `min` pushes the one behind it as a line is dragged. Dragged back, they return.
- A double click on a line brings back the `reset_to` of the panes beside it.
- `when_collapsed` lets a pane be closed, by the app or by dragging on where nothing can shrink any more, and says what shows in its place. That is as large as it wants to be. With `empty()`, no line is left either, and the app is to offer another way to open the pane.
- What is in a closed pane keeps its state, but does not show and takes no input. To let go of it, give the pane `empty()` while it is closed.
- The lines do not take the focus. Their role is `splitter`, named by number from 1 on.

A `line` can `inherit_state` to change while the pointer is on it or holds it. Without one, there is no gap between the panes, and the user takes hold of where they meet.

### The safe area

What the system puts over the edges of a window, such as a title bar's buttons or an on-screen keyboard, is its safe area. The layout knows of it everywhere, but keeps clear of it only where asked:

- `safe_area()` pads an element on the sides where it reaches the edges of the window, and nowhere else. It says what to do, not where: the same element in the middle of the window is not padded.
- A background is not kept back, so it goes under what the system shows.
- `scroll` and `collection` always pad their content, and scroll it under.
- `covered_by` adds an area of one's own, such as a toolbar over a list.

### Title bars

A window has the title bar of the system, unless it is opened with `window(…).hidden_title_bar(height)`. The content then fills the window up to the top, and only the system's buttons lie over it, in a band of that height. On macOS they are centered in it, as far in from the left as from the top, but at most 19 points: in a higher band they stay near the corner. On Windows they are as high as the band.

A `title_bar` is a row without a look for the top of such a window. It is at least as high as the band, keeps clear of the buttons where it lies under them, and dragging it moves the window. There can be one over the whole width, or one for each region that goes up to the top:

```rust
row([
    column([title_bar([]), sidebar]),
    column([title_bar([text("Notes")]).background(ground), page]),
])
```

Only those under the buttons keep clear of them, whichever these are as the sidebar comes and goes. Without any `title_bar`, `safe_area()` keeps clear of the band, `window_drag()` has an element move the window, and `WindowInfo::controls` tells how far the buttons reach in from each side. On Windows, their symbols are light or dark as the text of the title bar under them is.

In full screen, macOS brings its menu bar and title bar over the top of the window when the pointer goes there. Each `title_bar` at the top moves down with them, over the content, which stays where it is. Give it a background for that, or the content shows through. A line below it stays with the content.

### Scrollbars

`scroll`, `collection` and `text_area` have bars where there is more than they show. When those show follows the settings of the system, also as they change, unless `scrollbars` says otherwise, on an element or in a `Style`:

| | the bars show |
|---|---|
| `Scrollbars::Always` | all the time, beside the content, which gets 12 points less room |
| `Scrollbars::Hover` | over the content, while the pointer is in the element and while it scrolls |
| `Scrollbars::Scrolling` | over the content, while it scrolls |
| `Scrollbars::Hidden` | never |

- The mouse drags the thumb. A press beside it scrolls by what shows at once, and goes on while it is held. Neither moves the focus nor changes what is selected.
- The thumb goes toward the color of text while the pointer is on it or holds it. A bar stays as long as the pointer is on it. While it does not show, what is under it gets the clicks.
- A finger does not take hold of a bar, but scrolls the content.
- On Windows, a bar has buttons at its ends while the pointer is on it or it always shows, where there is room for them. They scroll as far as a notch of the wheel does.
- On macOS, a bar in a corner of the window ends where the corner begins to cut it off.

`scrollbar` sets the color.

### Scrolling from the app

`on_scroll` tells where a `scroll`, `collection` or `text_area` is:

```rust
collection(items, ListLayout::fitted_rows(), row_of).on_scroll(move |at, _| {
    show_button.set(!at.is_at_end());
    if at.items().end + 20 >= count {
        load_more();
    }
})
```

It runs after layout and before drawing, at first and when anything it tells changed, at most once a frame. That may also come from the size of the window or from the content. What the handler changes shows in the same frame; when that moves something again, handlers hear of it in the next one. `by` tells whether the user, the app or only layout moved it. Two lists that follow each other each pass on only what the user does.

With a fitted layout, `offset` and `content` are only about right. Go by `items`, `is_at_start` and `is_at_end` there.

To scroll, `track` a `NodeHandle`:

```rust
handle.scroll_to(ScrollTarget::key(&id).align(ScrollAlign::Center).animate(motion));
heading.reveal();
```

| Target | Where it goes |
|---|---|
| `start()`, `end()` | the ends |
| `offset(x, y)`, `by(x, y)` | so far into the content, or so far from where it is |
| `index(i)`, `key(&key)` | an item of a collection |
| `place(place)` | where it was, as `on_scroll` told |

- An item moves as little as shows it. With `align`, it goes to the start, the center or the end of the view.
- `reveal` is for any element: all that scrolls around it moves as little as shows it.
- Without `animate`, it is there at once. With it, a long way starts a few views before its end. When the user scrolls, it stops there.

To come back to where a list was, keep `at.place()` and go to `ScrollTarget::place` in `init`, which happens before the list first shows. In a collection it is the first item in view that is found again, whatever came before it. If that is gone, it goes as far as it was scrolled.

## Input

- `on_click` is for the pointer alone. `on_press` is a button: it takes the focus from Tab, and Space and Enter press it.
- `on_drag` gets every move until the button goes up, wherever the pointer is. `DragPhase::Cancel` comes instead when the system takes the pointer away: undo what the drag did. With `on_click` on the same element, that runs after the drag ended where the pointer hardly moved: less than 3 points, or 10 for a finger.
- `on_slide` is a slider: it takes drags, presses beside the thumb and keys, and tells the new value.
- `on_toggle` is a checkbox or a switch: a click, Space or sliding its thumb, if it has one, turns it on or off. Enter is left to what is around, such as a dialog.
- `on_choose` is for what holds several choices, of which one is chosen. It takes the focus once for all of them, and the arrow keys, Home and End choose among those that can be. Each choice takes the pointer with an `on_click` of its own.
- Handlers get an `EventCx`, to close the window, open another or quit.

What an element shows by itself, such as a `canvas` or a `surface`, often needs more than these: see [gestures](#gestures).

### The shape of the pointer

Text fields and [selectable text](#selecting-text) show the I-beam by themselves, and everything else the arrow, buttons too. `cursor` sets another shape for an element and what is in it:

```rust
canvas(chart).cursor(Cursor::Crosshair)
```

- The innermost element that has a shape decides. One that is set shows on a disabled element too.
- While a button is held, the shape stays that of what was pressed, wherever the pointer goes.
- `ResizeColumn` and `ResizeRow` are for a line between two regions, and `ResizeFrame` for an edge or a corner of a box, named by its `Grip`.
- `Grab` and `Grabbing` are for content that is moved around in its view, such as a map. Windows has no such hand and shows arrows in four directions. What is [dragged somewhere else](#drag-and-drop) needs no shape set: it shows the arrow, or that it is copied, linked or refused.
- A finger shows no pointer and changes no shape.

### Fingers

The same handlers serve a mouse, a pen and fingers, with these differences for fingers:

- Nothing is hovered.
- What is smaller than 40 points can be pressed from a little outside, the nearest first. How it looks and is laid out does not change.
- The focus moves and the caret is placed when the finger lifts, not when it goes down.
- A finger that moves away in a direction something around can scroll no longer presses anything, but scrolls that. Lifted while it moves, it lets the scrolling go on and slow down, until it ends, a finger touches the window or the content reaches its end.
- An element with `on_drag` gets the finger at once and keeps it. With `drag_along`, it gets only fingers that start out in that direction and leaves the others to what scrolls. `on_slide` does so, and `on_toggle` with a thumb.
- A long press is a click of the secondary button, for `on_secondary_click` and `context_menu`. It comes while the finger is still down, or on Windows when it lifts. On a tab that can be dragged, it comes when the finger lifts without having moved. In a text field and on selectable text a long press selects a word at once and opens the `context_menu`, if there is one. The selection gets a handle at each end to change it with.
- A tap on a text field shows the on-screen keyboard, where the system has one. The field scrolls out from under it, if something around it scrolls.

One finger is followed at a time, except by [gestures](#gestures). [Automation](automation.md#fingers) can simulate them.

Whether a finger taps, slides or is held, and how scrolling slows down after it, can be left to the system. Where it is not, the library finds out by itself. What then happens is the same code for both: what scrolls and how far, what is selected and what a long press does.

### Gestures

`gestures` hands the input on any element to a `GestureRecognizer`, which finds out what the user means by it. Those in the module `gesture` are for what is common, and a tuple combines up to six:

```rust
canvas(draw).gestures((
    gesture::tap().on_tap(|tap, _| …),
    gesture::drag().threshold(4.0).on_drag(|drag, _| …),
    gesture::pan_zoom().on_pan(|pan, _| …).on_zoom(|zoom, _| …),
))
```

- `tap` is for a button or a finger, once or several times in a row.
- `long_press` is for the primary button or a finger held in one place.
- `drag` moves something inside the element. It tells where it began, how far it went and the modifiers held now, also as they change.
- `hover` follows the pointer while nothing is pressed.
- `pan_zoom` moves around and zooms: with the wheel or two fingers on a touchpad, with Control or Command and the wheel, by pinching, with two fingers on a touch screen and with the middle button. `wheel`, `button` and `one_finger` change that. In something that scrolls, `WheelUse::Scroll` leaves the wheel to that.

Positions are in points from the top left of the element. On a `surface`, `picture` is the same place in pixels of what it shows.

For anything else, implement the trait:

```rust
impl GestureRecognizer for Fly {
    type State = Held;

    fn wants(&self) -> Wants {
        Wants::none()
            .keys(KeyPriority::BeforeShortcuts)
            .button(Button::Secondary)
    }

    fn input(&self, held: &mut Held, input: &Input, cx: &mut GestureCx) -> Response {
        match input {
            Input::Key(key) if key.place == Some(Key::Character("w".into())) => …,
            _ => Response::Ignore,
        }
    }
}
```

`wants` declares the kinds of input it gets; the rest does what it does without it. The state is kept for each element, so a view can make the recognizer anew each time. `input` answers what is to become of the input:

- `Ignore` leaves it to others: a press to `on_click` and `on_drag`, a wheel to what scrolls around the element, and a key to what it is bound to.
- `Watch` says that it cannot tell yet. It hears on of what is pressed. `Input::Cancel` comes when something else takes that, such as scrolling.
- `Claim` takes it: what is pressed until all of it is up, and the others get `Input::Cancel`. A wheel or a key is taken once.

What a recognizer wants comes to it before `on_click`, `on_drag` and `context_menu` of the same element, and before those around it. A press goes on outside the element. In a tuple, the first is asked first.

- `keys` come while the focus is on the element or in it. While a text field has the focus, they are for that alone. When the focus or the keyboard goes elsewhere, keys that are down are told to go up. The priority tells when they come:
  - `KeyPriority::BeforeShortcuts` is before they do what they are bound to. The element needs `focusable`, or something in it does.
  - `KeyPriority::AfterShortcuts` is for keys that nothing else had a use for. Without a focus, they go to the outermost element of the window, or of the dialog that has the keyboard. So there it gets all keys that the window does not use.
  - With both, a key that is not claimed comes twice, and `KeyInput::priority` tells which it is.
- `modifiers` tells when others are held than before. All input has those held anyway.
- With `GestureCx::wake_at`, `Input::Time` comes at a time.
- `GestureCx::secondary_click` opens the `context_menu`, for a press of the secondary button that turned out not to be a drag.

### Keys

Keys send actions, and elements handle actions with `on_action`:

```rust
actions![Rename];

app.set_keymap(
    keymap()
        .bind("mod-e", action::Save, "")
        .bind("enter", Rename, "FileList && !TextInput"),
);
```

`actions!` declares those of an app. The ones the library knows are in the module `action`.

`mod` is Command on macOS and Control elsewhere. The last argument is the context: names given with `key_context` on the way to the focus, or by the library (`TextInput` for all text fields, `TextArea` for those of many lines, `Button`, `Slider`, `Toggle`, `Choice`, `Tabs`, `DropDown`, `MenuBar`, `Collection`, `Popover`, `Dialog`), with `&&`, `||`, `!` and parentheses. The binding in the deepest context is tried first, then the one bound later. An action goes to the innermost element around the focus that handles it.

Some actions come with keys but do nothing until an element handles them, such as `Save` with `mod-s`. The library does others by itself unless an element handles them: `CloseWindow`, and `Minimize`, `Zoom` and `ToggleFullScreen`, the last two where the window can be resized. On macOS `Hide`, `HideOthers`, `ShowAll`, `BringAllToFront` and `About` are such too.

Tab goes through what is `focusable`. A collection counts once, and arrows move inside it. From one of its items, Tab goes on to the buttons in that item.

### Text input

`text_input` shows the value a view gives it and tells of each change with `on_change`; the view stores it. While an input method composes, nothing is told until it ends. `on_submit` is Enter. `leading` and `trailing` put elements inside the field, beside the text; a press on them goes to the field unless they take it.

`text_area` is the same for many lines. It breaks lines where they have no more room and is as high as its text, from `min_lines` up to `max_lines`, unless something else sizes it. Text that is higher scrolls inside.

Enter starts a new line in it, and `mod-enter` is `on_submit`, or without that what `confirms` in the dialog around it. Two actions do this, `NewLine` and `Confirm`, so a keymap can turn them around, such as for a chat:

```rust
app.set_keymap(
    keymap()
        .bind("enter", action::Confirm, "TextArea")
        .bind("shift-enter", action::NewLine, "TextArea"),
);
```

### Selecting text

Text that is not in a field can be selected and copied where `selectable` is set, on a `text` or on what is around several:

```rust
column([text(&device.name), text(&device.address)]).selectable()
```

- A window has one such selection. A drag goes from one text to the next, wherever they are in the window, and leaves out those that are not selectable. Text in a button or anything else that is pressed is not.
- It has nothing to do with the focus. `mod-a` and `mod-c` go to what has the focus first. If that does not use them, they select all selectable text in the window, or in the dialog that has the keyboard, and copy what is selected.
- Copied texts that are beside each other have a tab between them, and others a line break. Of a text that ends in "…", all is copied.
- The selection goes when something else is pressed, when a field gets the focus and when one of its texts changes.
- In a collection, what is selected stays in one item, and `mod-a` from outside leaves items out. The selection goes when its item is scrolled so far away that the collection drops it.
- `selection` sets the color behind it, for all text inside the element it is set on.

### Copy and paste

A handler puts something in the clipboard with `cx.copy`. That is a text, or a `DataOffer` with one thing in several formats:

```rust
button("Copy address").on_press(move |cx| cx.copy(&address))

row([...])
    .focusable(Focusable::Tab)
    .on_action(&action::Copy, move |cx| {
        let offer = DataOffer::new()
            .value(clip.id)
            .custom("com.example.clip", clip.to_bytes())
            .text(&name);
        cx.copy(offer)
    })
    .on_paste([Format::value::<ClipId>(), Format::Files], move |data, cx| {
        if let Some(id) = data.value::<ClipId>() {
            duplicate(*id);
        } else if let Some(files) = data.files() {
            import(files, cx);
        }
    })
```

- The formats are `text`, `url`, `files`, `image`, `html`, bytes under a name of the app's own with `custom`, and `value`. Those that say the most go first: other apps may take the first they know.
- A `value` is of any type and stays inside the app. Where it is large, offer an ID and look it up.
- `image_with` and `custom_with` make what they offer only once something asks for it.
- `on_paste` takes what is pasted while the focus is on the element or in it, if that is in one of its formats. Else what is around is asked. The formats also decide whether `cx.can(action::Paste)` says so, for the item of a menu.
- `DataReceived` tells with `has` which formats there are. `value`, `text`, `url` and `files` are there at once. `image`, `html` and `custom` hand what they get to a closure, on systems that take time for it later.

### Drag and drop

`draggable` lets the user drag an element, and says in what formats, as for the clipboard. `on_drop` takes what is dropped on an element, from this app or another:

```rust
clip_row.draggable(move |_| DataOffer::new().value(id).text(&name))

row([...])
    .drop_effect(move |data, at| {
        let takes = data.has(Format::value::<ClipId>()) || data.has(Format::Files);
        at.show(&over, takes.then_some(()));
        if takes { at.effect } else { DropEffect::Refuse }
    })
    .on_drop(move |data, at, cx| …)
```

- `draggable` runs once, as the drag begins. A copy of the element follows the pointer. A finger holds the element first. Escape gives up.
- `drop_effect` is asked as the pointer moves, and says what a drop there would do: `Move`, `Copy`, `Link` or `Refuse`. What is refused is offered to what is around. Without it, all is taken, with `at.effect`.
- `at.effect` is `Move` for what is from this app and `Copy` for what is from another. With `copyable` on what is dragged, it is `Copy` while Option, or Control on Windows, is held.
- `at.show` sets a state for as long as `drop_effect` goes on saying so, to show where something would go. It is `None` again after the drop, and when the drag goes on elsewhere or ends.
- `on_taken`, on what is dragged, runs after an `on_drop` that moved it, to take it away where it was.

What is dragged out of the window can go to another window of the app, which gets the `value` too, or to other apps in the formats these know. With only a `value`, it stays in the app: others refuse it. They can copy the rest. With `moves_out` they can move it as well, and `on_taken` runs then.

#### Between which

With `drop_slots`, `at.index` tells between which of the elements right inside it something would go: 0 is before the first. `at.from` tells which of them is dragged, if one is. A `collection` and a `tab_strip` have such slots by themselves:

```rust
let gap = state(None);
column(rows)
    .drop_slots(Direction::Column)
    .drop_effect(move |_, at| {
        at.show(&gap, at.index);
        at.effect
    })
    .on_drop(move |data, at, _| put(data.value(), at.index))
```

The view reads `gap` and draws a line there, or makes room. An element that is `absolute` is not one of the slots, so a line can be among them. The index counts what is dragged where it still is: `from` and `from + 1` both leave it in its place.

## Popovers and dialogs

`cx.open` opens what is over the window or beside it:

```rust
.on_press(|cx| {
    cx.open(alert(|cx| question(cx)));
    cx.open(dialog("Export", |cx| export_form(cx)));
    cx.open(window("Settings", Settings).size(480.0, 320.0));
})
```

| | `alert` | `dialog` |
|---|---|---|
| title and close button | none | the system's close button, over the top of the content; a `title_bar` there shows the title |
| place | the middle of the window | the middle at first, and the user can move it |
| the window behind | takes no input, and `scrim` covers it with a color | goes on as before, or takes no input with `modal()` |

What is in them is any element. The closure runs again with each view, so they follow the states they read. Both belong to their window: they stay over it and go with it, and also with the component that opened them. For one that stands alone, open a `window`.

`cx.close()` closes the innermost thing around the handler: the menu it is in, else the dialog, else the window. `cx.window_handle()` names the window.

A `WindowHandle` names a window, a dialog, an alert or a [file picker](#files), to use from anywhere: `activate()` brings it to the front with the keyboard, and `close()` closes it. While it names nothing that is open, both do nothing. `cx.open` returns one, or `track` takes one made before:

```rust
let exporting = WindowHandle::new(); // kept in the state of the component

.on_press(move |cx| {
    cx.open(dialog("Export", |cx| export_form(cx)).track(&exporting));
})
```

Where the handle names one that is open already, no second one opens. That one comes to the front and shows the new content, title and settings instead, without being asked. It stays where it is, a window also as large as it is, and components of the same type keep their state. With another `key`, they start anew. A dialog and an alert do not turn into each other, nor into a window: the one before closes and another opens, and so for a dialog over another window. Without `track`, each `cx.open` opens another, and a `dialog` steps aside so that the title bars of those before it stay in sight.

Under an alert or a `modal()` dialog, `activate()` brings a dialog in front of the others, but the keyboard stays with what is over it.

A state can say whether one is open:

```rust
column([…]).opens(&s.exporting, dialog("Export", |cx| export_form(cx)))
```

`opens` takes a `State<bool>`, which turns to `false` when the user, `cx.close()` or a handle closes the dialog. This changes nothing about the element it is on, but the dialog goes with it. `track` works here as well, to bring it to the front.

Escape, the close button and the keys that close windows ask `on_close_request`, on the dialog or on anything in it. Returning `false` keeps it open. `cx.close()` and handles do not ask.

In a dialog or an alert, Enter presses what `confirms`, wherever the focus is, and Space what has the focus. Where nothing `confirms`, Enter presses nothing. In a menu or a drop-down opened from a dialog, Enter chooses as usual. This is the same on all systems.

A view can place popovers. They then show for as long as it does. `on_dismiss` asks for them to go, after Escape or a press outside, and the view decides.

The focus moves into them and returns when they go.

They are windows of the system, so they can reach beyond the window they belong to. A popover is moved or flipped to stay on the screen. While one is open, scrolling moves only what is in it, not what is behind.

### Menus, drop-downs and hints

What an element opens by itself needs no state in the app. The library keeps whether it shows; the closure says what:

```rust
row([...]).context_menu(move |cx| list_of_what_to_do(cx))
```

- `context_menu` opens at the pointer, on a click of the secondary button or a long press. The key for menus opens it too, or Shift+F10 or on macOS Control+Enter.
- `drop_down` opens below a button, at least as wide.
- `submenu` opens beside an item of a menu, when the pointer rests on it or on an arrow to the right.
- `hint` shows when a mouse rests on the element. It takes no input.

Any element can be in them. The closure runs when they open, and again with each view while they show, so they follow the states they read. A press outside, Escape or `cx.close()` closes them, a menu with all its submenus.

What is `focusable(Focusable::TabAndHover)` in them is an item: the focus follows the mouse over it, arrows move between items, and typing the start of a name goes to it. A look for `FOCUSED` is all an item needs. If one is `selected`, the focus starts there.

`item` and `separator` say what is in a menu without a look, and only what menus of a system can show as well:

```rust
[
    item("Rename").shortcut("enter").on_choose(move |cx| rename(cx)),
    item("Pinned").checked(pinned).on_choose(move |_| pin()),
    separator(),
    item("Copy").disabled(!cx.can(action::Copy)).sends(action::Copy),
    item("Sort by").submenu([item("Name"), item("Date")]),
]
```

`sends` sends an action to where the menu was opened, such as a text field, and `can` tells whether a field there would do it. The keys bound to the action show beside it. `shortcut` shows others instead, and binds nothing. `ViewCx::shortcut` tells which to show.

`access_key` names a letter that chooses the item in an open menu, on systems that have such keys. `Text::access_key` shows it, underlined once the keyboard is used for menus.

A component library draws them, as [lorius-kit](kit.md#menus) does. `Flyout::outside`, returned from the closure instead of an element, shows a menu by other means: it gets the place, and calls `choose` on the item that was chosen.

### Menu bars

`standard_menus` has the menus that apps have in common. It is changed by naming items after the actions they send:

```rust
standard_menus()
    .with(action::Settings)
    .with(action::Save)
    .after(action::Save, [item("Export…").on_choose(move |cx| export(cx))])
    .replace(action::Undo, item("Take Back").sends(action::Undo))
    .without(action::ToggleFullScreen)
    .menu(item("Device").access_key('d').submenu([item("Pair").sends(Pair)]))
```

- The library or the system does what is in it from the start. `with` adds what the app has to handle: `Settings`, `New`, `Open`, `Save`, `SaveAs`, `Print` and `Find`. All of them have the usual keys.
- Where the items are, what they say and the order of the menus follow the system. The order of the calls changes nothing, but for several `menu`s or several items at the same place. A `menu` of the app's own comes after "View".
- The words are English.
- Windows has no "Window" menu, unless something is put `before` or `after` an item of it. Settings and Exit are under "File" there and About under "Help". The app handles `About` itself: without that, it is disabled.
- An array of `item`s with submenus in place of `standard_menus()` is a menu bar with nothing else.

What an item `sends` goes to what has the focus, and from there outward, as a key does. While nothing on that way handles the action, the item is disabled. While an alert or a modal dialog is open, so is all that belongs to the window behind it.

What the menus are is one thing, and where they show another. macOS shows menus outside of windows, and `WindowInfo::has_system_menu_bar` tells so. There, `system_menu_bar` has it show them while the window is in front. It takes no room. A window without one gets the menus of the app, "Edit" and "Window". Icons and `danger` do not show there. The system adds what it adds to every app, such as dictation. On Windows, `system_menu_bar` does nothing.

`window_menu_bar` is a menu bar in the window without a look. It can be in a `title_bar`. A component library chooses between the two, as the [`menu_bar`](kit.md#menu-bars) of lorius-kit does.

- A press on a title opens its menu. While one is open, the pointer opens the next by coming on its title.
- F10, or Alt alone, moves the keyboard to the bar and back. Arrows go through the menus, Enter or down opens one, and Escape leads back out.
- Alt with the `access_key` of a title opens its menu; then the letter of an item is enough. Keys that are bound to something the focus handles come before that.

`folded(button, rest)` has the bar show its titles only while it is used, and else a button that opens the first menu, with something after it. These stay as they are meanwhile: a text field among them keeps its text, and gets the focus back.

`as_button(button)` has a button in place of the titles, for where there is no room for them. It opens one menu that has the others in it as submenus. F10 and Alt move the keyboard to it. The letters of the menus work once it is open.

A window has one menu bar of each kind.

## Files

The system's own dialogs have the user pick files:

```rust
.on_press(|cx| {
    cx.open(file_picker(|files, cx| show(files)).multiple());
    cx.open(file_picker(|files, cx| show(files)).filter(extensions("Images", ["png", "jpg"])));
    cx.open(file_picker(|folders, cx| list(folders)).filter(folders()));
    cx.open(save_picker("Untitled.txt", |file, cx| save(file)));
})
```

What a `file_picker` picks is up to `filter`: files with some `extensions`, `folders()`, or `any_file()`, which is what it picks without a filter. Several add up. `title` tells what it is for and `confirm_label` what the button says. When the user picks nothing, only `on_cancel` runs.

With `start_in`, it starts in that folder every time. With `start_default`, it starts where the user last picked something in the app, and in that folder only if they have not yet. On macOS, that lasts until the app ends. Without either, the system chooses.

A picker opens as a dialog does, with `cx.open` or `opens`, and goes with what opened it. The user can go on with the window or dialog it is opened from. With `modal()`, that takes no input until it closes. Closing it through a handle counts as picking nothing, but turning the state of `opens` to `false` runs no handler. Opening one with a handle that names a picker over the same window brings that one to the front and leaves it as it is.

| | macOS | Windows |
|---|---|---|
| place | a window over it, or a sheet on it with `modal()` | a window over it |
| several filters | together; to save, the user chooses a type | the user chooses one |
| files and folders | either | only folders |
| `title` | the title of a window to save, else a line in it | the title |

### File handles

What the user picks comes as a `FileHandle`, which names a file or a folder. An app can make one from a path, too, and `join` makes one for something in a folder. None of this looks at the disk: whether something is there, and what, `stat` tells.

```rust
let file = folder.join("notes.txt");
file.write(notes, cx, |written, cx| …);
file.read(cx, |bytes, cx| …);
file.read_range(0..4096, cx, |bytes, cx| …);
file.stat(cx, |stat, cx| …);      // its kind, size and time of change
folder.entries(cx, |entries, cx| …);
```

These run on other threads, so the window goes on meanwhile, and hand an `io::Result` to the closure. It runs even if the dialog it was asked in has closed, but not once the window has. What is done to the same path happens in the order it was asked for, and the app does not end before everything is written. What does not fit, such as reading a folder, is an error.

- `name()` is for showing. `path()` gives the path as it is, for other libraries. It is an `Option`, as not every system tells apps of paths.
- `==` compares the paths as they are written. Two that differ can still name the same file, which `is_same` finds out.
- `absolute()` makes a relative path start at the root, at once and without looking at the disk. `canonicalize` finds the one path without links and `..`. On Windows, it is without `\\?\` where it means the same.

## Images

```rust
image(Image::file("photos/cat.jpg")).width(240.0)
image(Image::encoded(include_bytes!("logo.svg"))).height(32.0)
image(avatar.clone()).fit(Fit::Cover).size(40.0, 40.0).radius(20.0)
```

An `Image` tells where a picture comes from: a file, what a file holds, or pixels. The system decodes the formats it knows, such as PNG, JPEG, GIF and TIFF, turned as the file says and with its colors in sRGB. WebP and SVG work everywhere. Of an animation, the first frame shows.

Without a size, a picture shows at its own, a pixel for each point. `density(2.0)` is for one made for displays with twice the pixels. Set the width or the height alone and the other follows; `max_width` and `max_height` shrink it in its shape. In a row or column it does not stretch unless `align_self` says so. In a box of another shape, `fit` tells how it fills that, and `anchor` where it lies; `Fit::ScaleDown` never shows it larger than its own size. Rounded corners and a border cut it off. `pixelated` shows pixels as squares.

Pictures are read on other threads. Until then an image takes no room, so set its size where what is around it should not move. `ViewCx::image_status` tells how far one is, and why it failed, which is also logged.

The same picture is read once for all windows, and let go some time after nothing shows it. A file is not watched for changes. Data in memory is known by where it is: keep an `Image` of pixels or of a `Vec` in the state of a component, as one made in a view is another picture each time. Data that is `'static` can be named in a view.

`Image::variants` has every window show the one of many that is for its language, for light or dark and for its scale. The one before stays until the next is read. [assets.md](assets.md) tells how to define them, and other images that come with an app, in a file.

Only what is needed for the size a picture shows at goes to the GPU, and it stays smooth when it is small. SVG is drawn for the pixels it covers, so it is sharp at any size; while that changes, the last drawing is stretched. Text in it takes the fonts of the system. Files it refers to are not read, but pictures inside it show.

### Pixels

`Image::pixels` takes a `Pixels`, with a `PixelFormat` and a plane of bytes for each part of it. Those with alpha tell by `Alpha` whether colors are multiplied by it.

Formats with chroma, such as `Nv12`, are what cameras and videos have. They go to the GPU as they are. Each has a `Yuv`, which tells what the numbers mean. There is no default: a wrong guess shows as slightly wrong colors. `Yuv::JPEG` is what JPEG files have, and video in HD is mostly `Bt709`, `Limited` and `Left`. HDR is not supported, and colors of BT.2020 are not converted from its wider primaries.

### Decoders of one's own

`App::register_decoder` adds a `Decoder` for another format, or in place of one there is. The one registered last is asked first, and those there always are come after all of them. The first that accepts a file is the only one to try it. It runs on other threads, and one that panics fails the picture, not the app.

`Decoder::open` returns a `Picture`, which tells its size at once and makes `Pixels` when asked. It is told how large the picture shows, to decode less for a small one or to draw at just that size.

## Surfaces

```rust
surface(&source).fit(Fit::Cover).radius(8.0).grow(1.0)
```

`surface` shows textures that change by themselves, such as video or a scene in 3D. It is part of the picture of the window: rounded corners, clipping and opacity apply to it, and other elements can lie over it. It has no size of its own. `fit`, `anchor` and `pixelated` are as for an [image](#images), but its own size is a physical pixel for each of its pixels.

Its `SurfaceSource` is asked before each frame of the window, on the thread of the UI, and returns a `SurfaceFrame` when there is something else to show. No view runs for that, and the window is drawn again only for a new frame. Keep the source in the state of a component. The `SurfaceCx` it is given has the device to make textures with, the size to draw at, in physical pixels, and the time. A source that shows in several places is asked for each; it returns its latest frame unless `SurfaceCx::shows` tells that it is there already.

What draws a frame must have finished on the GPU before it is returned, as nothing waits for it. What is given to `SurfaceFrame::keep` is dropped once no element shows the frame and the GPU is done with it, on any thread. Use it to know when a texture can be drawn into again.

`surface_sender()` is a source for what draws on a thread of its own. A clone of the `SurfaceSender` in it goes there, tells the device and the size, and takes frames with `send`. Only the last one sent shows. After the GPU was lost, the device is another and frames of the one before must not be sent.

Textures come from the [device](gfx.md) or, by `gfx::os`, from an IOSurface or from another device of Direct3D.

### Flows

With the feature `media-interposer`, on macOS and Windows, `flow_source(domain, id)` is a source that shows a flow of [lorius-media-interposer](media-interposer.md), without copying where that is on the GPU that draws the window. The flow may come and go: nothing shows without a writer, and the last grain stays while no new one comes. Its `max_hold` must be at least 3. Colors are shown as if they were in sRGB, so those of HDR or with wider primaries are not right, which is logged.

The latest grain shows, unless `FlowSource::delay` asks for grains to show some time after their own, by the [clock](media-interposer.md#times-and-clocks) of the flow:

```rust
let camera = flow_source(&domain, camera_id)
    .clock("studio", studio_clock)
    .delay(Duration::from_millis(100));
```

- Flows with the same clock and the same delay show together. Sound that [`flow_audio`](audio.md#flows) plays with that delay fits them. The delay counts to the moment the frame is on the screen, as the system foretells it.
- `clock` is needed only for clocks other than those of the system.
- The delay has to be longer than what grains take to come, and the flow's `history` long enough to still hold what is due.
- Without the clock, times or enough history, the latest grain shows and why is logged.

## Languages

`App::set_languages` tells which languages an app has. `language()` is the one of them that the user prefers most in the settings of the system, or that `EventCx::set_language` chose. Every view runs again when it changes. Standard menus are in English, unless `App::add_lorius_strings` has them otherwise. [assets.md](assets.md#strings) tells how to do both by a file, which also has them in Japanese, and to have functions made for the strings of an app.

`ViewCx::set_title` changes the title a window was opened with.

## Drawing

`canvas` calls its function with a `Painter`, whose origin is the top left of the element. It is drawn again when its view runs, and as its place, its size or the clips around it change. What the function reads by itself, such as a `Cell`, does not have it called when that changes. What it can draw is in [gfx.md](gfx.md); `Painter::text` adds text, `Painter::icon` icons, and `Painter::picture` [images](#images).

Windows draw only when something changed or moves, and only where it did:

- Each window, menus and dialogs included, keeps the commands it was last drawn with. An element that looks the same is not visited for the next picture; its commands are taken over. The room to make the next picture in is shared by all windows, and let go of when nothing was drawn for a second.
- The commands that differ tell where the picture does. The GPU draws only there, in a few boxes, or everywhere if these take more than half of the window. So what scrolls all of a window gains nothing.
- What fades, scales or turns is drawn once into a texture of its own, which is kept until the motion ends as long as only the motion changes it.
- What is in a `transformed` has such a texture too, and is drawn again as a whole when anything in it changes, each `canvas` included.
- What a `surface` shows, and a `canvas` whose view ran, is always drawn.

## Structure

```
crates/lorius-ui/src/
  core/        elements, the tree, state, layout, focus and keys
  behavior/    pressing, sliding, gestures, tables, menus and text fields, without a look
  text/        shaping and rasterizing with the system's fonts
  files/       file handles, reading and writing, and what picks files
  image/       reading, decoding and keeping pictures
  surface/     what others draw on the GPU
  render/      from the tree to a gfx canvas
  platform/    the boundary to the system, and one without a screen
  automation/  see automation.md
```

Everything above `platform/` is the same on every system. Time comes through that boundary as well, so tests decide it.

On macOS, a window shows IOSurfaces as the contents of a `CALayer`. While a window is resized, drawing waits for the GPU, so that the content follows the window's edge closely; it can still be a frame late at times. When a view changes size inside a window that does not, the content changes in the same frame, where a `CAMetalLayer` is one frame late.

macOS draws what is its own, such as window buttons, by the SDK an app is linked against: before 26, in the old design and smaller. The development shell of this repository has a newer one; an app that uses Lorius has to see to its own.

On Windows, a window shows a swap chain through DirectComposition, and a change of size waits until the picture for it is on the screen. Text comes from DirectWrite, without colored edges, and input methods work through the Text Services Framework. The library draws the window buttons of `hidden_title_bar`; a press on them, snap layouts included, is the system's. An Interaction Context tells what fingers do and how scrolling goes on after them. It also shows the square of a long press, where that is a click of the secondary button.

## Checking

```
cargo test -p lorius-ui --features automation
```

It opens no window. A few tests need a GPU. [automation.md](automation.md) tells how to test an app and how to drive one that runs.
