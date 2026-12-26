/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What Lorius says, from `strings/en.ncl` of lorius-build.

use crate::core::language::lorius_string;

pub fn about(app: &str) -> String {
    lorius_string("about")
        .unwrap_or("About {app}")
        .replace("{app}", app)
}

pub fn all_files() -> &'static str {
    lorius_string("all_files").unwrap_or("All Files")
}

pub fn bring_all_to_front() -> &'static str {
    lorius_string("bring_all_to_front").unwrap_or("Bring All to Front")
}

pub fn close() -> &'static str {
    lorius_string("close").unwrap_or("Close")
}

pub fn close_window() -> &'static str {
    lorius_string("close_window").unwrap_or("Close Window")
}

pub fn copy() -> &'static str {
    lorius_string("copy").unwrap_or("Copy")
}

pub fn cut() -> &'static str {
    lorius_string("cut").unwrap_or("Cut")
}

pub fn edit() -> &'static str {
    lorius_string("edit").unwrap_or("Edit")
}

pub fn enter_full_screen() -> &'static str {
    lorius_string("enter_full_screen").unwrap_or("Enter Full Screen")
}

pub fn exit() -> &'static str {
    lorius_string("exit").unwrap_or("Exit")
}

pub fn file() -> &'static str {
    lorius_string("file").unwrap_or("File")
}

pub fn find() -> &'static str {
    lorius_string("find").unwrap_or("Find…")
}

pub fn full_screen() -> &'static str {
    lorius_string("full_screen").unwrap_or("Full Screen")
}

pub fn help() -> &'static str {
    lorius_string("help").unwrap_or("Help")
}

pub fn hide(app: &str) -> String {
    lorius_string("hide")
        .unwrap_or("Hide {app}")
        .replace("{app}", app)
}

pub fn hide_others() -> &'static str {
    lorius_string("hide_others").unwrap_or("Hide Others")
}

pub fn menu() -> &'static str {
    lorius_string("menu").unwrap_or("Menu")
}

pub fn minimize() -> &'static str {
    lorius_string("minimize").unwrap_or("Minimize")
}

pub fn new() -> &'static str {
    lorius_string("new").unwrap_or("New")
}

pub fn open() -> &'static str {
    lorius_string("open").unwrap_or("Open…")
}

pub fn paste() -> &'static str {
    lorius_string("paste").unwrap_or("Paste")
}

pub fn print() -> &'static str {
    lorius_string("print").unwrap_or("Print…")
}

pub fn quit(app: &str) -> String {
    lorius_string("quit")
        .unwrap_or("Quit {app}")
        .replace("{app}", app)
}

pub fn redo() -> &'static str {
    lorius_string("redo").unwrap_or("Redo")
}

pub fn save() -> &'static str {
    lorius_string("save").unwrap_or("Save")
}

pub fn save_as() -> &'static str {
    lorius_string("save_as").unwrap_or("Save As…")
}

pub fn select_all() -> &'static str {
    lorius_string("select_all").unwrap_or("Select All")
}

pub fn services() -> &'static str {
    lorius_string("services").unwrap_or("Services")
}

pub fn settings() -> &'static str {
    lorius_string("settings").unwrap_or("Settings…")
}

pub fn show_all() -> &'static str {
    lorius_string("show_all").unwrap_or("Show All")
}

pub fn undo() -> &'static str {
    lorius_string("undo").unwrap_or("Undo")
}

pub fn view() -> &'static str {
    lorius_string("view").unwrap_or("View")
}

pub fn window() -> &'static str {
    lorius_string("window").unwrap_or("Window")
}

pub fn zoom() -> &'static str {
    lorius_string("zoom").unwrap_or("Zoom")
}
