/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! The [`Action`](crate::Action)s that Lorius has itself.

crate::actions![
    FocusNext,
    FocusPrevious,
    FocusLeft,
    FocusRight,
    FocusUp,
    FocusDown,
    /// Moves the focus to the first item of a collection, and selects it.
    FocusFirst,
    /// Moves the focus to the last item of a collection, and selects it.
    FocusLast,
    /// Moves the focus among items by as much as shows at once, and selects the one it comes to.
    FocusPageUp,
    /// Moves the focus among items by as much as shows at once, and selects the one it comes to.
    FocusPageDown,
    /// Moves the focus among items, and selects those from where selecting started.
    ExtendLeft,
    /// Moves the focus among items, and selects those from where selecting started.
    ExtendRight,
    /// Moves the focus among items, and selects those from where selecting started.
    ExtendUp,
    /// Moves the focus among items, and selects those from where selecting started.
    ExtendDown,
    /// Opens the item of a collection with the focus.
    OpenItem,
    /// Drops the focus.
    Blur,
    /// Presses the button with the focus, or turns what has it on or off.
    Activate,
    /// Takes the next of the choices with the focus.
    ChooseNext,
    /// Takes the previous of the choices with the focus.
    ChoosePrevious,
    /// Takes the first of the choices with the focus.
    ChooseFirst,
    /// Takes the last of the choices with the focus.
    ChooseLast,
    /// Asks for the tab after the one shown. An app that has tabs handles it.
    NextTab,
    /// Asks for the tab before the one shown. An app that has tabs handles it.
    PreviousTab,
    /// Moves the slider with the focus a step on.
    Increase,
    /// Moves the slider with the focus a step back.
    Decrease,
    /// Moves the slider with the focus to its start.
    ToMinimum,
    /// Moves the slider with the focus to its end.
    ToMaximum,
    /// Opens the context menu of what has the focus or is around it.
    OpenMenu,
    /// Opens what goes with the item of a menu with the focus.
    OpenSubmenu,
    /// Closes the submenu with the focus.
    CloseSubmenu,
    /// Takes the popover or dialog with the focus away.
    Dismiss,
    /// Accepts what a field, popover or dialog holds. Where nothing in a dialog handles it, it
    /// presses what [`confirms`](crate::InteractExt::confirms).
    Confirm,
    /// Gives up editing a field.
    Cancel,
    /// Ends the line in a field of many lines.
    NewLine,
    Copy,
    Cut,
    Paste,
    SelectAll,
    Undo,
    Redo,
    Quit,
    /// Moves the keyboard to the menu bar in the window, or back from there.
    FocusMenuBar,
    /// Goes to the menu after the one of a menu bar that is open or has the focus.
    NextMenu,
    /// Goes to the menu before the one of a menu bar that is open or has the focus.
    PreviousMenu,
    /// Asks for the app's settings. The app handles it.
    Settings,
    /// Asks for something new, such as a document. The app handles it.
    New,
    /// Asks to open something. The app handles it.
    Open,
    /// The app handles it.
    Save,
    /// Asks to save under another name. The app handles it.
    SaveAs,
    /// The app handles it.
    Print,
    /// Asks for what searches. The app handles it.
    Find,
    /// Closes the window, which may refuse as when the user closes it.
    CloseWindow,
    Minimize,
    /// Makes the window as large as is of use, or as it was before.
    Zoom,
    /// Has the window fill the screen, or be as it was before.
    ToggleFullScreen,
    /// Tells of the app. Where the system does not do that by itself, the app handles it.
    About,
    /// Hides the app, where the system can.
    Hide,
    /// Hides the other apps, where the system can.
    HideOthers,
    /// Shows all apps that are hidden, where the system can.
    ShowAll,
    /// Brings all windows of the app to the front, where the system can.
    BringAllToFront,
];
