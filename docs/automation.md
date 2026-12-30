# Automation

Tests and tools can use an app as a person does, without permission to record the screen or to control the computer. There are two ways, with the same operations: in a test, without a window, and from outside, on an app that runs.

Both need the feature `automation`, which releases leave out.

## In a test

```rust
use lorius::automation;

#[test]
fn adding() {
    let mut app = automation::open(Counter { step: 1 }, 480.0, 320.0);
    app.find("button 'Add'").click();
    assert_eq!(app.find("text").name(), "1");
}
```

- Nothing is on the screen. Everything but the system's windows and input methods is what runs in an app.
- Time stands still until `advance`, which also draws the frames in between.
- What cannot be done panics and says what there is.
- `open_window` takes a `window(…)`, and `TestApp::start` what `run` takes.

## From outside

Start the app with the path of a socket to listen at, or on Windows the name of a pipe, such as `\\.\pipe\counter`. A `lorius` command connects to it.

```
export LORIUS_AUTOMATION=/tmp/counter.sock
my-app &
lorius wait "button 'Add'"
lorius click "button 'Add'"
lorius outline
lorius snapshot counter.png
```

`cargo run -p lorius --features automation --bin lorius` builds and runs the command; without arguments it lists what it can do. It exits with 0 when it did what was asked, 1 when it could not, and 2 when it was called wrongly.

An app that listens stays behind other windows and does not take the keyboard from them.

Without the environment variable, the app does not listen, even with the feature. Only programs of the user that runs the app can connect.

A program can do the same with `automation::Client`. Without this crate, write one JSON object on a line and read one back:

```
{"do":"click","target":"button 'Add'"}
"done"
{"do":"find","target":"text"}
{"found":{"role":"text","name":"1","value":null,"states":[],"frame":[16.0,16.0,400.0,18.0]}}
{"do":"click","target":"button 'Remove'"}
{"failed":"nothing is button 'Remove'\n…"}
```

## The outline

```
window "Counter" 480x320
  text "0"
  button "Add" focusable
```

Each line is an element: its role, its name, its value after `=`, and which of `focusable`, `focused`, `selected`, `open` and `disabled` it is. Elements that say nothing are left out, and what is in them moves up.

- The role is what `role` sets. Without it, it is `text`, `image`, `text-input`, `text-area`, `list`, `popover`, `dialog`, `alert`, `file-picker`, `save-picker` or `window`, or `element` for something else that has a label or responds to the user.
- The name is what `label` sets, else the text in it. A text field is named after its placeholder.
- The value is what `value` sets, or the text of a field.

A [menu bar](ui.md#menu-bars) is a `menu-bar` with a `menu-item` for each menu, wherever it shows. The items of its menus are listed while those are closed too. A click on one of these chooses it; nothing else can be done with it. Titles that show only while the bar is used are listed too, but not to be clicked until then. `set_has_system_menu_bar` and `set_controls` try in a test what is different on the other system, and `set_covered_top` what bars of the system do in full screen.

A collection lists only the items it has built, those near what shows. Scroll to reach others.

## Targets

A target is a role, a name in quotes and states, in any order, each optional. ` > ` looks inside another element, at any depth.

```
button 'Add'
dialog 'Rename' > text-input focused
```

It must mean exactly one element; otherwise the operation fails and lists what there is. Names must match as a whole.

`key` takes keys as a [keymap](ui.md#keys) does, and `alt` for Alt pressed alone.

A click can be made with keys held down: `click_holding("shift")` in a test, `lorius click "list-item 'B'" mod-shift` from outside.

`drag` holds the button from the middle of an element on. In a test, `drag_off` starts at a distance from it, and from outside two more numbers do: `lorius drag "text 'Name'" -40 0 120 18`. `selected_text`, or `lorius selected`, tells what text is selected then, in the field with the focus or else [outside of fields](ui.md#selecting-text). `drag_with` holds another button, or modifiers: `lorius middle-drag "'map'" 40 0` from outside.

What a drag takes [out of the window](ui.md#drag-and-drop) goes nowhere while an app is driven. In a test, `take_dragged(effect)` has another app take it and returns what that gets, and `drop_dragged` on an element drops it there, also in another window. `drop_from_outside(offer)` drops something from another app on an element and returns the effect. `set_clipboard(offer)` puts something in the clipboard as another app does, and `clipboard()` tells the text in it.

`scroll` turns the wheel, `scroll_holding("mod", 0.0, 40.0)` with modifiers held, and `pinch` pinches on a touchpad. `hold_key("w")` leaves a key down until `release_key("w")`, or modifiers such as `shift`, for what goes on meanwhile.

`cursor` tells the [shape of the mouse pointer](ui.md#the-shape-of-the-pointer) where it was moved last, which pictures do not show.

Before the pointer goes to an element, what it is in scrolls to show it. The operation fails if the element is disabled or if something covers it.

## File pickers

The system's dialogs for [files](ui.md#files) do not show while an app is driven. The outline has a `file-picker` or a `save-picker` in their place, named by its `title`, and what a modal one is over takes no input until it is answered. `choose_files(["a.png"])` picks files in the one that opened last, and `cancel_files()` picks nothing. From outside, that is `lorius choose-files a.png` and `lorius cancel-files`. It fails if the picker would not take these, by its filters or by how many there are.

In a test, files are read and written at once, on the thread of the test.

## Fingers

These work on a computer without a touch screen too:

- `tap` touches an element. It can miss the middle by a distance, to try what is reached from outside.
- `long_press` holds a finger on it for as long as that takes, without waiting.
- `swipe` moves a finger and has it rest before it is lifted, so what scrolls stays where it is. It starts at the middle, or with `swipe_off` at a distance from it, such as on a handle of selected text.
- `flick` lifts the finger while it moves, so scrolling goes on.
- `cancelled_swipe` ends with the system taking the finger away.
- `two_fingers` moves two at once, and closer together or further apart.

What is different for fingers is in [ui.md](ui.md#fingers). What simulated fingers do is always found out by the library, never by the system. So `long_press` clicks the secondary button before the finger lifts, on Windows too.

## Pictures

`snapshot` draws the window with its popovers and dialogs once more, and needs no permission. It shows what the app draws, not what the system adds, such as window buttons and the shadow of a dialog.

Everything else tells how things are once [motions](ui.md#motion) have ended. From outside, `snapshot` waits for that too, but not for what repeats without an end. In a test, it shows what is amid a motion; `advance` goes on to its end.

It waits for [images](ui.md#images) and files that are still read or written, too. In a test there is nothing to wait for: they are read at once, on the thread of the test.
