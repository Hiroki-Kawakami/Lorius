/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Drives a running app from the command line. See `docs/automation.md`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use lorius::Button;
use lorius::automation::{Client, Operation, Reply};

pub(crate) const USAGE: &str = "  \
  outline                    list what every window shows
  find TARGET                tell of one element
  count TARGET               tell how many elements there are
  selected                   tell what text is selected
  cursor                     tell the shape of the mouse pointer
  wait TARGET [SECONDS]      wait until there is one such element, 5 seconds by default
  click TARGET [HELD]        HELD is modifiers such as mod or mod-shift
  double-click TARGET        also secondary-click
  tap TARGET [X Y]           with a finger, X and Y from its middle
  long-press TARGET          with a finger
  swipe TARGET [FX FY] X Y   move a finger by X and Y, from FX and FY off its middle
  cancelled-swipe TARGET X Y have the system take the finger away at the end
  flick TARGET X Y           lift the finger while it moves, for scrolling to go on
  two-fingers TARGET X Y SCALE
                             move two by X and Y, to SCALE times as far apart
  hover TARGET
  drag TARGET [FX FY] X Y    move as with swipe, with the button held
  secondary-drag TARGET X Y  also middle-drag
  scroll TARGET X Y [HELD]   show what is X further right and Y further down
  pinch TARGET SCALE         on a touchpad
  key KEY                    such as mod-shift-s or enter, or alt alone
  hold-key KEY               leave it down, or modifiers such as shift
  release-key KEY
  type TEXT                  into the field with the focus
  compose TEXT               as an input method does before it is typed
  choose-files PATH...       in the file picker that opened last
  cancel-files               close it without choosing
  snapshot PATH [WINDOW]     write a picture as PNG

TARGET is role 'name' state..., each optional, inside others with >:
  \"button 'Add'\"   \"dialog > text-input focused\"

The app is the one listening at the path in LORIUS_AUTOMATION.";

/// How long an app may take to start.
const START: Duration = Duration::from_secs(5);

pub(crate) enum Command {
    Run(Operation),
    Wait(String, Duration),
}

pub(crate) fn parse(args: &[String]) -> Option<Command> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let click = |target: &str, secondary, count| Operation::Click {
        target: target.into(),
        secondary,
        count,
        held: String::new(),
    };
    let operation = match args[..] {
        ["wait", target] => return Some(Command::Wait(target.into(), Duration::from_secs(5))),
        ["wait", target, seconds] => {
            let timeout = Duration::try_from_secs_f64(seconds.parse().ok()?).ok()?;
            return Some(Command::Wait(target.into(), timeout));
        }
        ["outline"] => Operation::Outline,
        ["selected"] => Operation::Selected,
        ["cursor"] => Operation::Cursor,
        ["find", target] => Operation::Find {
            target: target.into(),
        },
        ["count", target] => Operation::Count {
            target: target.into(),
        },
        ["click", target] => click(target, false, 1),
        ["click", target, held] => Operation::Click {
            target: target.into(),
            secondary: false,
            count: 1,
            held: held.into(),
        },
        ["double-click", target] => click(target, false, 2),
        ["secondary-click", target] => click(target, true, 1),
        ["tap", target] => Operation::Tap {
            target: target.into(),
            x: 0.0,
            y: 0.0,
        },
        ["tap", target, x, y] => Operation::Tap {
            target: target.into(),
            x: x.parse().ok()?,
            y: y.parse().ok()?,
        },
        [swipe @ ("swipe" | "cancelled-swipe"), target, x, y] => Operation::Swipe {
            target: target.into(),
            from_x: 0.0,
            from_y: 0.0,
            x: x.parse().ok()?,
            y: y.parse().ok()?,
            cancel: swipe == "cancelled-swipe",
        },
        ["swipe", target, from_x, from_y, x, y] => Operation::Swipe {
            target: target.into(),
            from_x: from_x.parse().ok()?,
            from_y: from_y.parse().ok()?,
            x: x.parse().ok()?,
            y: y.parse().ok()?,
            cancel: false,
        },
        ["flick", target, x, y] => Operation::Flick {
            target: target.into(),
            x: x.parse().ok()?,
            y: y.parse().ok()?,
        },
        ["long-press", target] => Operation::LongPress {
            target: target.into(),
        },
        ["hover", target] => Operation::Hover {
            target: target.into(),
        },
        [
            drag @ ("drag" | "secondary-drag" | "middle-drag"),
            target,
            x,
            y,
        ] => Operation::Drag {
            target: target.into(),
            from_x: 0.0,
            from_y: 0.0,
            x: x.parse().ok()?,
            y: y.parse().ok()?,
            button: match drag {
                "secondary-drag" => Button::Secondary,
                "middle-drag" => Button::Middle,
                _ => Button::Primary,
            },
            held: String::new(),
        },
        ["drag", target, from_x, from_y, x, y] => Operation::Drag {
            target: target.into(),
            from_x: from_x.parse().ok()?,
            from_y: from_y.parse().ok()?,
            x: x.parse().ok()?,
            y: y.parse().ok()?,
            button: Button::Primary,
            held: String::new(),
        },
        ["scroll", target, x, y] => scroll(target, x, y, "")?,
        ["scroll", target, x, y, held] => scroll(target, x, y, held)?,
        ["pinch", target, scale] => Operation::Pinch {
            target: target.into(),
            scale: scale.parse().ok()?,
        },
        ["two-fingers", target, x, y, scale] => Operation::TwoFingers {
            target: target.into(),
            x: x.parse().ok()?,
            y: y.parse().ok()?,
            scale: scale.parse().ok()?,
        },
        ["key", key] => Operation::Key { key: key.into() },
        ["hold-key", key] => Operation::HoldKey { key: key.into() },
        ["release-key", key] => Operation::ReleaseKey { key: key.into() },
        ["type", text] => Operation::Type { text: text.into() },
        ["compose", text] => Operation::Compose { text: text.into() },
        // The app may run in another directory.
        ["choose-files", ref paths @ ..] if !paths.is_empty() => Operation::ChooseFiles {
            paths: paths
                .iter()
                .map(std::path::absolute)
                .collect::<Result<_, _>>()
                .ok()?,
        },
        ["cancel-files"] => Operation::CancelFiles,
        ["snapshot", path] => snapshot(path, None)?,
        ["snapshot", path, window] => snapshot(path, Some(window.into()))?,
        _ => return None,
    };
    Some(Command::Run(operation))
}

fn scroll(target: &str, x: &str, y: &str, held: &str) -> Option<Operation> {
    Some(Operation::Scroll {
        target: target.into(),
        x: x.parse().ok()?,
        y: y.parse().ok()?,
        held: held.into(),
    })
}

/// The app writes the picture, and may run in another directory.
fn snapshot(path: &str, target: Option<String>) -> Option<Operation> {
    let path = std::path::absolute(path).ok()?;
    Some(Operation::Snapshot { path, target })
}

pub(crate) fn run(command: Command) -> ExitCode {
    let Some(path) = std::env::var_os("LORIUS_AUTOMATION").map(PathBuf::from) else {
        eprintln!("lorius: LORIUS_AUTOMATION is not set");
        return ExitCode::from(2);
    };
    let reply = Client::connect(&path, START).and_then(|mut client| match &command {
        Command::Run(operation) => client.run(operation),
        Command::Wait(target, timeout) => client.wait(target, *timeout),
    });
    match reply {
        Ok(Reply::Done) => {}
        Ok(Reply::Outline(outline)) => print!("{outline}"),
        Ok(Reply::Count(count)) => println!("{count}"),
        Ok(Reply::Selected(text)) => println!("{text}"),
        Ok(Reply::Cursor(cursor)) => println!("{cursor:?}"),
        Ok(Reply::Found(found)) => {
            let value = found.value.map_or(String::new(), |v| format!(" = {v:?}"));
            let states: String = found.states.iter().map(|s| format!(" {s}")).collect();
            let [x, y, width, height] = found.frame;
            println!(
                "{} {:?}{value}{states} at {x},{y} {width}x{height}",
                found.role, found.name
            );
        }
        Ok(Reply::Failed(why)) => {
            eprintln!("lorius: {}", why.trim_end());
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("lorius: {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
