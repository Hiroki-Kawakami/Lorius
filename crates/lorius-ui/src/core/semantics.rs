/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! What a window shows in words: elements by role and name, for finding them from outside.

use std::fmt::{self, Write};

use lorius_gfx::Rect;

use crate::behavior::menu::MenuItem;
use crate::core::focus::Focusable;
use crate::core::menus::ShownWhile;
use crate::core::popover::{Form, PopoverNode};
use crate::core::style::Condition;
use crate::core::tree::{Node, NodeKind, Tree};

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Item {
    pub(crate) role: String,
    pub(crate) name: String,
    pub(crate) value: Option<String>,
    pub(crate) states: Vec<&'static str>,
    pub(crate) frame: Rect,
    /// `None` for the window itself and for file pickers.
    pub(crate) node: Option<usize>,
    pub(crate) is_picker: bool,
    /// Of an item that no element shows now: its place in each of the menus of the node.
    pub(crate) in_menus: Vec<usize>,
    pub(crate) children: Vec<Item>,
}

/// Of an element without a role that has a name or responds to the user.
const PLAIN: &str = "element";

impl Tree {
    /// The window with everything in it, popovers, dialogs and file pickers last.
    pub(crate) fn describe(&self, title: &str) -> Item {
        let size = self.metrics.size;
        let mut children = Vec::new();
        if let Some(root) = self.root {
            self.describe_node(root, &mut children);
        }
        for popover in self.popovers() {
            children.push(self.describe_popover(popover));
        }
        for picker in &self.pickers {
            let options = &picker.spec.options;
            let role = match options.saves {
                Some(_) => "save-picker",
                None => "file-picker",
            };
            children.push(Item {
                role: role.into(),
                name: options.title.clone().unwrap_or_default(),
                value: options.saves.clone(),
                is_picker: true,
                ..Item::default()
            });
        }
        Item {
            role: "window".into(),
            name: title.into(),
            frame: Rect::new(0.0, 0.0, size.width, size.height),
            children,
            ..Item::default()
        }
    }

    fn describe_popover(&self, index: usize) -> Item {
        let node = self.node(index);
        let (role, title) = match &node.kind {
            NodeKind::Popover(PopoverNode {
                form: Form::Dialog { title, .. },
                ..
            }) => match title {
                Some(title) => ("dialog", title.as_str()),
                None => ("alert", ""),
            },
            _ => ("popover", ""),
        };
        let mut children = Vec::new();
        for &child in &node.children {
            self.describe_node(child, &mut children);
        }
        Item {
            in_menus: Vec::new(),
            is_picker: false,
            role: node.role.as_deref().unwrap_or(role).into(),
            name: node.label.as_deref().unwrap_or(title).into(),
            value: None,
            states: states(node),
            frame: node.frame,
            node: Some(index),
            children,
        }
    }

    /// Adds the node to `out`, or what is in it when there is nothing to say of the node.
    fn describe_node(&self, index: usize, out: &mut Vec<Item>) {
        let node = self.node(index);
        if let NodeKind::Empty = node.kind
            && node.on.menus.is_some()
        {
            // Of several, the last is shown.
            if self.system_bar == Some(index) && self.metrics.has_system_menu_bar {
                out.push(Item {
                    role: "menu-bar".into(),
                    node: Some(index),
                    children: self.describe_menus(index),
                    ..Item::default()
                });
            }
            return;
        }
        if let NodeKind::Empty | NodeKind::Popover(_) = node.kind {
            return;
        }
        let mut children = Vec::new();
        let header = self.header_of(index);
        let others = node.children.iter().filter(|&&i| Some(i) != header);
        let inside = header.iter().chain(others);
        for &child in inside.filter(|&&i| !self.node(i).left_out) {
            if self.node(child).on.shown_while != Some(ShownWhile::Unused) {
                self.describe_node(child, &mut children);
            } else if !self.is_hidden(child) {
                // It is beside the menu bar rather than one of its menus.
                self.describe_node(child, out);
            }
        }
        let on = &node.on;
        let responds = on.on_click.is_some()
            || on.takes_secondary()
            || on.on_drag.is_some()
            || on.gestures.is_some()
            || on.focusable != Focusable::None
            || node.item.is_some();
        let role = match (&node.role, &node.kind) {
            (Some(role), _) => role,
            (None, NodeKind::Text(_)) => "text",
            (None, NodeKind::Image(_)) => "image",
            (None, NodeKind::Collection(_)) => "list",
            // What is set on a component is on the root of its view too.
            (None, NodeKind::Component(_)) => {
                out.append(&mut children);
                return;
            }
            _ if node.label.is_some() || responds => PLAIN,
            _ => {
                out.append(&mut children);
                return;
            }
        };
        let mut value = node.value.as_deref().map(str::to_owned);
        let own = match &node.kind {
            NodeKind::Text(text) => Some(text.text.as_str().to_owned()),
            NodeKind::Field(field) => {
                value = value.or_else(|| Some(field.edit.shown().to_string()));
                Some(field.placeholder.as_str().to_owned())
            }
            _ => None,
        };
        // What scrolls holds things; it is not named after them.
        let only_text = !node.scrolls()
            && !children.is_empty()
            && children.iter().all(|child| child.role == "text");
        let name = match (&node.label, own) {
            (Some(label), _) => label.to_string(),
            (None, Some(own)) => own,
            (None, None) if only_text => {
                let words: Vec<String> = children.drain(..).map(|child| child.name).collect();
                words.join(" ")
            }
            (None, None) => String::new(),
        };
        // Its popover tells of them while it is open.
        if node.on.menus.is_some() && node.shown.is_none() {
            children = self.describe_menus(index);
        }
        out.push(Item {
            in_menus: Vec::new(),
            is_picker: false,
            role: role.into(),
            name,
            value,
            states: states(node),
            frame: self.frame_in_window(index),
            node: Some(index),
            children,
        });
    }

    /// The items of the menus on node `index`, which no element shows.
    fn describe_menus(&self, index: usize) -> Vec<Item> {
        fn describe(items: &[MenuItem], node: usize, at: &[usize]) -> Vec<Item> {
            let items = items.iter().enumerate().filter(|(_, item)| !item.separator);
            items
                .map(|(place, item)| {
                    let in_menus = [at, &[place]].concat();
                    let value = item
                        .checked
                        .map(|on| if on { "checked" } else { "unchecked" });
                    Item {
                        role: "menu-item".into(),
                        name: item.text.as_str().to_owned(),
                        value: value.map(str::to_owned),
                        states: if item.disabled {
                            vec!["disabled"]
                        } else {
                            Vec::new()
                        },
                        node: Some(node),
                        children: describe(&item.submenu, node, &in_menus),
                        in_menus,
                        ..Item::default()
                    }
                })
                .collect()
        }
        let menus = self.node(index).on.menus.as_deref().unwrap_or_default();
        describe(&self.enabled_items(menus), index, &[])
    }
}

fn states(node: &Node) -> Vec<&'static str> {
    let is = |condition| node.condition.contains(condition);
    let focusable = node.on.focusable != Focusable::None || node.item.is_some();
    let focusable = focusable && !is(Condition::DISABLED);
    [
        (focusable, "focusable"),
        (is(Condition::FOCUSED), "focused"),
        (is(Condition::SELECTED), "selected"),
        (is(Condition::OPEN), "open"),
        (is(Condition::DISABLED), "disabled"),
    ]
    .into_iter()
    .filter_map(|(holds, name)| holds.then_some(name))
    .collect()
}

impl Item {
    /// In a line, without what is in it.
    pub(crate) fn line(&self) -> String {
        let mut line = self.role.clone();
        if !self.name.is_empty() {
            let _ = write!(line, " {:?}", self.name);
        }
        if let Some(value) = &self.value {
            let _ = write!(line, " = {value:?}");
        }
        if self.role == "window" {
            let _ = write!(line, " {}x{}", self.frame.width, self.frame.height);
        }
        for state in &self.states {
            let _ = write!(line, " {state}");
        }
        line
    }

    fn write(&self, depth: usize, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(out, "{:depth$}{}", "", self.line(), depth = depth * 2)?;
        for child in &self.children {
            child.write(depth + 1, out)?;
        }
        Ok(())
    }
}

/// A line for each element, those inside another one step further in.
impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(0, f)
    }
}

const STATES: [&str; 5] = ["focusable", "focused", "selected", "open", "disabled"];

/// `role 'name' state…`, each of them optional, inside others with ` > `:
/// `dialog 'Rename' > button 'OK'`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Query(Vec<Step>);

#[derive(Debug, Clone, Default, PartialEq)]
struct Step {
    role: Option<String>,
    name: Option<String>,
    states: Vec<String>,
}

impl Query {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let fail = |why: &str| format!("query {text:?}: {why}");
        let mut steps = vec![Step::default()];
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            let step = steps.last_mut().expect("starts with one");
            match c {
                c if c.is_whitespace() => {}
                '>' if *step == Step::default() => return Err(fail("nothing before >")),
                '>' => steps.push(Step::default()),
                '\'' | '"' => {
                    let mut name = String::new();
                    loop {
                        match chars.next() {
                            Some('\\') => name.extend(chars.next()),
                            Some(end) if end == c => break,
                            Some(other) => name.push(other),
                            None => return Err(fail("the name does not end")),
                        }
                    }
                    if step.name.replace(name).is_some() {
                        return Err(fail("two names"));
                    }
                }
                c => {
                    let mut word = String::from(c);
                    let in_word = |c: &char| !c.is_whitespace() && !"'\">".contains(*c);
                    while let Some(c) = chars.next_if(in_word) {
                        word.push(c);
                    }
                    if STATES.contains(&word.as_str()) {
                        step.states.push(word);
                    } else if step.role.replace(word).is_some() {
                        return Err(fail("two roles"));
                    }
                }
            }
        }
        if steps.last() == Some(&Step::default()) {
            return Err(fail("nothing to find"));
        }
        Ok(Self(steps))
    }

    /// The items in `item`, itself included, that it means.
    pub(crate) fn find<'a>(&self, item: &'a Item) -> Vec<&'a Item> {
        fn visit<'a>(steps: &[Step], item: &'a Item, found: &mut Vec<&'a Item>) {
            let here = steps[0].holds(item);
            if here && steps.len() == 1 {
                found.push(item);
            }
            let inside = if here && steps.len() > 1 {
                &steps[1..]
            } else {
                steps
            };
            for child in &item.children {
                visit(inside, child, found);
            }
        }
        let mut found = Vec::new();
        visit(&self.0, item, &mut found);
        found
    }
}

impl Step {
    fn holds(&self, item: &Item) -> bool {
        self.role.as_ref().is_none_or(|role| *role == item.role)
            && self.name.as_ref().is_none_or(|name| *name == item.name)
            && self.states.iter().all(|s| item.states.contains(&&**s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(role: &str, name: &str, children: Vec<Item>) -> Item {
        Item {
            role: role.into(),
            name: name.into(),
            children,
            ..Item::default()
        }
    }

    #[test]
    fn queries_find_by_role_name_state_and_place() {
        let mut ok = item("button", "OK", vec![]);
        ok.states = vec!["focusable"];
        let dialog = item("dialog", "Don't", vec![ok]);
        let window = item("window", "", vec![item("button", "OK", vec![]), dialog]);
        let count = |query: &str| Query::parse(query).unwrap().find(&window).len();
        assert_eq!(count("button"), 2);
        assert_eq!(count("button 'OK'"), 2);
        assert_eq!(count("'OK' focusable"), 1);
        assert_eq!(count(r"dialog 'Don\'t' > button"), 1);
        assert_eq!(count("window > dialog > button \"OK\""), 1);
        assert_eq!(count("text"), 0);
        for wrong in ["", "> a", "a >", "'a", "a b", "'a' 'b'"] {
            assert!(Query::parse(wrong).is_err(), "{wrong}");
        }
    }
}
