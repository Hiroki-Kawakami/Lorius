/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::cell::RefCell;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use crate::automation::{TestApp, open};
use crate::platform::WindowId;
use crate::*;

/// A folder that goes with the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let process = std::process::id();
        let path = std::env::temp_dir().join(format!("lorius-files-{process}-{name}"));
        fs::create_dir_all(&path).expect("a folder to test in");
        Self(path)
    }

    fn handle(&self) -> FileHandle {
        FileHandle::from(&*self.0)
    }

    fn with(self, name: &str, bytes: &[u8]) -> Self {
        fs::write(self.0.join(name), bytes).expect("a file to test with");
        self
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

type Handler = Rc<dyn Fn(&mut EventCx)>;

/// What it says it did, and whether what is bound to a state is open.
#[derive(Clone)]
struct Told {
    log: State<Vec<String>>,
    shown: State<bool>,
    placed: State<bool>,
    dialog: WindowHandle,
}

impl Told {
    fn say(&self, what: impl Into<String>) {
        self.log.update(|log| log.push(what.into()));
    }
}

struct Page {
    told: Told,
    handler: Handler,
    bound: Option<fn(&Told) -> FilePicker>,
}

impl Component for Page {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), cx: &mut ViewCx) -> Element {
        let run = Rc::clone(&self.handler);
        let (shown, inner) = (self.told.shown.clone(), Rc::clone(&self.handler));
        let handle = self.told.dialog.clone();
        let button = |name: &str, run: Handler| row([text(name)]).on_press(move |cx| run(cx));
        let inside = move |_: &mut ViewCx| button("Inside", Rc::clone(&inner));
        let part = if cx.read(&self.told.placed) {
            let part = component(Part(Rc::clone(&self.handler)));
            match self.bound {
                Some(bound) => row([part]).opens(&shown, bound(&self.told)),
                None => row([part]),
            }
        } else {
            row([empty()])
        };
        column([
            row([text("Go")]).on_press(move |cx| run(cx)),
            row([text("Dialog")]).on_press(move |cx| {
                cx.open(dialog("Dialog", inside.clone()).track(&handle));
            }),
            part,
        ])
    }
}

struct Part(Handler);

impl Component for Part {
    type State = ();

    fn init(&self, _: &mut InitCx) {}

    fn view(&self, _: &(), _: &mut ViewCx) -> Element {
        let run = Rc::clone(&self.0);
        row([text("Part")]).on_press(move |cx| run(cx))
    }
}

fn show_with(
    bound: Option<fn(&Told) -> FilePicker>,
    handler: impl Fn(&Told, &mut EventCx) + 'static,
) -> (TestApp, Told) {
    let told = Told {
        log: state(Vec::new()),
        shown: state(false),
        placed: state(true),
        dialog: WindowHandle::new(),
    };
    let own = told.clone();
    let page = Page {
        told: told.clone(),
        handler: Rc::new(move |cx| handler(&own, cx)),
        bound,
    };
    (open(page, 400.0, 300.0), told)
}

fn show(handler: impl Fn(&Told, &mut EventCx) + 'static) -> (TestApp, Told) {
    show_with(None, handler)
}

/// What `ask` is told once it is asked in a handler.
fn ask<T: 'static>(ask: impl Fn(&mut EventCx, Box<dyn FnOnce(T, &mut EventCx)>) + 'static) -> T {
    let answer = Rc::new(RefCell::new(None));
    let to = Rc::clone(&answer);
    let (mut app, _) = show(move |_, cx| {
        let to = Rc::clone(&to);
        ask(cx, Box::new(move |told, _| *to.borrow_mut() = Some(told)));
    });
    app.find("button 'Go'").click();
    answer.take().expect("an answer")
}

fn pick(told: &Told) -> FilePicker {
    let (chosen, cancelled) = (told.clone(), told.clone());
    file_picker(move |files, _| {
        let names: Vec<String> = files.iter().map(FileHandle::name).collect();
        chosen.say(names.join(" "));
    })
    .on_cancel(move |_| cancelled.say("cancelled"))
}

#[test]
fn a_name_is_the_last_part_that_is_left() {
    let name = |path: &str| FileHandle::from(Path::new(path)).name();
    assert_eq!(name("a/b.txt"), "b.txt");
    assert_eq!(name("a/b/.."), "a");
    assert_eq!(name("a/b/../c/."), "c");
    assert_eq!(name("a/.."), ".");
    assert_eq!(name("../.."), "..");
    #[cfg(unix)]
    assert_eq!(name("/a/../.."), "/");
    #[cfg(windows)]
    assert_eq!(name(r"C:\a\.."), r"C:\");
}

#[test]
fn a_handle_keeps_its_path_as_it_is() {
    let folder = FileHandle::from(Path::new("a"));
    let up = folder.join("b").join("..");
    assert_eq!(up.path(), Some(&*Path::new("a").join("b").join("..")));
    assert_ne!(up, folder);
    assert_eq!(folder.join("b"), FileHandle::from(PathBuf::from("a/b")));
    let whole = folder.absolute().expect("a current directory");
    let current = std::env::current_dir().expect("a current directory");
    assert_eq!(whole.path(), Some(&*current.join("a")));
}

#[test]
fn a_file_is_written_and_read() {
    let folder = Folder::new("written");
    let file = folder.handle().join("a.txt");
    let (mut app, told) = show(move |told, cx| {
        let (told, again) = (told.clone(), file.clone());
        file.write("0123456789", cx, move |written, cx| {
            written.expect("a file");
            let (whole, part, end) = (told.clone(), told.clone(), told.clone());
            let text = |bytes: std::io::Result<Vec<u8>>| {
                String::from_utf8(bytes.expect("bytes")).expect("text")
            };
            again.read(cx, move |bytes, _| whole.say(text(bytes)));
            again.read_range(2..5, cx, move |bytes, _| part.say(text(bytes)));
            again.read_range(8..20, cx, move |bytes, _| end.say(text(bytes)));
        });
    });
    app.find("button 'Go'").click();
    assert_eq!(told.log.get(), ["0123456789", "234", "89"]);
}

#[test]
fn what_is_there_is_told_apart() {
    let folder = Folder::new("stat").with("a.txt", b"abc");
    let (file, root) = (folder.handle().join("a.txt"), folder.handle());
    let own = file.clone();
    let stat = ask(move |cx, then| own.stat(cx, then)).expect("a file");
    assert_eq!((stat.kind, stat.size), (FileKind::File, 3));
    assert!(stat.modified.is_some());
    let own = root.clone();
    let stat = ask(move |cx, then| own.stat(cx, then)).expect("a folder");
    assert_eq!(stat.kind, FileKind::Folder);
    fs::create_dir(folder.0.join("b")).expect("a folder");
    let own = root.clone();
    let mut entries = ask(move |cx, then| own.entries(cx, then)).expect("entries");
    entries.sort_by_key(|(entry, _)| entry.name());
    let b = (root.join("b"), FileKind::Folder);
    assert_eq!(entries, [(file, FileKind::File), b]);
}

#[test]
fn what_does_not_fit_fails() {
    let folder = Folder::new("fails").with("a.txt", b"abc");
    let (file, root) = (folder.handle().join("a.txt"), folder.handle());
    let missing = root.join("none");
    let own = missing.clone();
    let stat = ask(move |cx, then| own.stat(cx, then));
    assert_eq!(stat.expect_err("nothing").kind(), ErrorKind::NotFound);
    let own = root.clone();
    assert!(ask(move |cx, then| own.read(cx, then)).is_err());
    let own = root.clone();
    assert!(ask(move |cx, then| own.write("", cx, then)).is_err());
    let own = file.clone();
    assert!(ask(move |cx, then| own.entries(cx, then)).is_err());
    let own = missing.clone();
    assert!(ask(move |cx, then| own.canonicalize(cx, then)).is_err());
    assert!(ask(move |cx, then| file.is_same(&missing, cx, then)).is_err());
}

#[test]
fn the_same_file_is_known_by_another_path() {
    let folder = Folder::new("same")
        .with("a.txt", b"abc")
        .with("b.txt", b"abc");
    fs::hard_link(folder.0.join("a.txt"), folder.0.join("c.txt")).expect("a link");
    let root = folder.handle();
    let around = root.join("..").join(root.name()).join("a.txt");
    let same = |one: &FileHandle, two: &FileHandle| {
        let (one, two) = (one.clone(), two.clone());
        ask(move |cx, then| one.is_same(&two, cx, then)).expect("both")
    };
    let a = root.join("a.txt");
    assert!(same(&a, &around));
    assert!(same(&a, &root.join("c.txt")));
    assert!(!same(&a, &root.join("b.txt")));
    assert!(same(&root, &root.join(".")));
    let found = |file: &FileHandle| {
        let file = file.clone();
        ask(move |cx, then| file.canonicalize(cx, then)).expect("a file")
    };
    assert_eq!(found(&a), found(&around));
    let path = found(&a).path().expect("a path").display().to_string();
    assert!(!path.starts_with(r"\\?\"), "{path}");
}

#[test]
fn what_was_asked_in_a_dialog_is_told_after_it() {
    let folder = Folder::new("after").with("a.txt", b"abc");
    let file = folder.handle().join("a.txt");
    let (mut app, told) = show(move |told, cx| {
        let told = told.clone();
        file.read(cx, move |bytes, cx| {
            told.say(format!("{} bytes", bytes.expect("bytes").len()));
            // The dialog is gone, and the window is not what this is about.
            cx.close();
        });
        cx.close();
    });
    app.find("button 'Dialog'").click();
    app.find("button 'Inside'").click();
    assert_eq!(told.log.get(), ["3 bytes"]);
    assert_eq!((app.count("dialog"), app.windows()), (0, 1));
}

#[test]
fn a_handler_told_of_a_file_closes_the_dialog_it_is_in() {
    let folder = Folder::new("closes");
    let file = folder.handle().join("a.txt");
    let (mut app, _) = show(move |_, cx| {
        file.write("", cx, |_, cx| cx.close());
    });
    app.find("button 'Dialog'").click();
    app.find("button 'Inside'").click();
    assert_eq!((app.count("dialog"), app.windows()), (0, 1));
    app.find("button 'Go'").click();
    assert_eq!(app.windows(), 0);
}

#[test]
fn a_picker_gives_what_was_chosen() {
    let (mut app, told) = show(|told, cx| {
        cx.open(pick(told).multiple().title("Pictures"));
    });
    app.find("button 'Go'").click();
    assert_eq!(app.count("file-picker 'Pictures'"), 1);
    app.choose_files(["a.png", "b.png"]);
    assert_eq!(app.count("file-picker"), 0);
    app.find("button 'Go'").click();
    app.cancel_files();
    assert_eq!(told.log.get(), ["a.png b.png", "cancelled"]);
    assert!(app.platform().pickers().is_empty());
}

#[test]
fn a_save_picker_starts_with_a_name() {
    let (mut app, told) = show(|told, cx| {
        let told = told.clone();
        cx.open(save_picker("Untitled.txt", move |file, _| {
            told.say(file.name())
        }));
    });
    app.find("button 'Go'").click();
    assert!(app.outline().contains("save-picker = \"Untitled.txt\""));
    app.choose_files(["b.txt"]);
    assert_eq!(told.log.get(), ["b.txt"]);
}

#[test]
fn only_what_filters_allow_is_chosen() {
    let folder = Folder::new("filters");
    let choose = |picker: fn(&Told) -> FilePicker, path: &Path| {
        let (mut app, _) = show(move |told, cx| {
            cx.open(picker(told));
        });
        app.find("button 'Go'").click();
        let paths = vec![path.into()];
        app.try_run(&automation::Operation::ChooseFiles { paths })
            .is_ok()
    };
    let images = |told: &Told| {
        let images = extensions("Images", ["png", ".jpg"]);
        pick(told).filter(images)
    };
    assert!(choose(images, Path::new("a.JPG")));
    assert!(!choose(images, Path::new("a.txt")));
    assert!(!choose(images, &folder.0));
    let any = |told: &Told| {
        pick(told)
            .filter(extensions("Text", ["txt"]))
            .filter(any_file())
    };
    assert!(choose(any, Path::new("a.png")));
    let only_folders = |told: &Told| pick(told).filter(folders());
    assert!(choose(only_folders, &folder.0));
    assert!(!choose(only_folders, Path::new("a.png")));
    let either = |told: &Told| pick(told).filter(folders()).filter(any_file());
    assert!(choose(either, &folder.0));
    assert!(choose(either, Path::new("a.png")));
}

#[test]
fn a_picker_starts_in_the_folder_there_is() {
    let folder = Folder::new("start").with("a.txt", b"");
    let root = folder.handle();
    let start = |at: FileHandle| {
        let (mut app, _) = show(move |told, cx| {
            cx.open(pick(told).start_in(&at));
        });
        app.find("button 'Go'").click();
        app.platform().pickers()[0].2.start_folder()
    };
    assert_eq!(start(root.clone()), Some(folder.0.clone()));
    assert_eq!(start(root.join("a.txt")), Some(folder.0.clone()));
    assert_eq!(start(root.join("none").join("a.txt")), None);
}

#[test]
fn a_default_to_start_in_is_kept_apart() {
    let folder = Folder::new("default").with("a.txt", b"");
    let at = folder.handle().join("a.txt");
    let (mut app, _) = show(move |told, cx| {
        cx.open(pick(told).start_default(&at));
    });
    app.find("button 'Go'").click();
    let options = &app.platform().pickers()[0].2;
    assert_eq!(options.start_folder(), None);
    assert_eq!(options.default_folder(), Some(folder.0.clone()));
}

#[test]
fn the_user_can_go_on_beside_a_picker() {
    let (mut app, told) = show(|told, cx| {
        cx.open(pick(told));
    });
    app.find("button 'Go'").click();
    app.find("button 'Go'").click();
    assert_eq!(app.count("file-picker"), 2);
    app.choose_files(["a"]);
    app.cancel_files();
    assert_eq!(told.log.get(), ["a", "cancelled"]);
}

#[test]
fn a_modal_picker_keeps_input_from_what_it_is_over() {
    let (mut app, _) = show(|told, cx| {
        cx.open(pick(told).modal());
    });
    app.find("button 'Dialog'").click();
    app.find("button 'Inside'").click();
    let over = app.platform().pickers()[0].1;
    assert_ne!(over, WindowId(0));
    assert_eq!(app.panels(), [over]);
    let click = |target: &str| automation::Operation::Click {
        target: target.into(),
        secondary: false,
        count: 1,
        held: String::new(),
    };
    assert!(app.try_run(&click("button 'Inside'")).is_err());
    assert!(app.try_run(&click("button 'Part'")).is_ok());
    app.cancel_files();
    app.cancel_files();
    app.find("button 'Inside'").click();
}

#[test]
fn a_picker_goes_with_what_opened_it() {
    let (mut app, told) = show(|told, cx| {
        cx.open(pick(told));
    });
    app.find("button 'Part'").click();
    assert_eq!(app.platform().pickers().len(), 1);
    told.placed.set(false);
    assert_eq!(app.count("file-picker"), 0);
    assert!(app.platform().pickers().is_empty());
    app.find("button 'Dialog'").click();
    app.find("button 'Inside'").click();
    assert_eq!(app.platform().pickers().len(), 1);
    told.dialog.close();
    app.advance(Duration::ZERO);
    assert_eq!((app.count("dialog"), app.count("file-picker")), (0, 0));
    assert!(app.platform().pickers().is_empty());
    assert!(told.log.get().is_empty());
}

#[test]
fn a_state_shows_a_picker() {
    let (mut app, told) = show_with(Some(pick), |_, _| {});
    let open = |app: &mut TestApp| {
        told.shown.set(true);
        assert_eq!(app.count("file-picker"), 1);
    };
    open(&mut app);
    app.choose_files(["a"]);
    assert!(!told.shown.get());
    open(&mut app);
    app.cancel_files();
    assert!(!told.shown.get());
    open(&mut app);
    told.shown.set(false);
    assert_eq!(app.count("file-picker"), 0);
    assert!(app.platform().pickers().is_empty());
    assert_eq!(told.log.get(), ["a", "cancelled"]);
}

#[test]
fn a_handle_names_a_picker() {
    let handle = WindowHandle::new();
    let own = handle.clone();
    let (mut app, told) = show(move |told, cx| {
        cx.open(pick(told).track(&own));
    });
    app.find("button 'Go'").click();
    let id = app.platform().pickers()[0].0;
    handle.activate();
    app.advance(Duration::ZERO);
    assert_eq!(app.platform().activated_picker(), Some(id));
    handle.close();
    app.advance(Duration::ZERO);
    assert_eq!(app.count("file-picker"), 0);
    assert!(app.platform().pickers().is_empty());
    assert_eq!(told.log.get(), ["cancelled"]);
}

#[test]
fn a_picker_that_is_open_is_not_replaced() {
    let handle = WindowHandle::new();
    let (mut app, _) = show(move |told, cx| {
        cx.open(pick(told).title("First").track(&handle));
        cx.open(pick(told).title("Second").track(&handle));
    });
    app.find("button 'Go'").click();
    assert_eq!(app.count("file-picker"), 1);
    assert_eq!(app.count("file-picker 'First'"), 1);
    assert_eq!(
        app.platform().activated_picker(),
        Some(app.platform().pickers()[0].0)
    );
}

#[test]
fn a_dialog_takes_the_place_of_a_picker() {
    let handle = WindowHandle::new();
    let (mut app, told) = show(move |told, cx| {
        cx.open(pick(told).track(&handle));
        cx.open(dialog("Instead", |_| text("instead")).track(&handle));
    });
    app.find("button 'Go'").click();
    assert_eq!((app.count("file-picker"), app.count("dialog")), (0, 1));
    assert_eq!(told.log.get(), ["cancelled"]);
}
