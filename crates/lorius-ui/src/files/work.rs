/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Does what handlers ask of files on other threads.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use crate::core::app::Token;
use crate::core::component::EventCx;
use crate::core::tree::Place;
use crate::platform::Waker;

const THREADS: usize = 4;

type Outcome = Box<dyn Any + Send>;
type Run = Box<dyn FnOnce() -> Outcome + Send>;
type Then = Box<dyn FnOnce(Outcome, &mut EventCx)>;

/// Something to do with files, and the handler for what comes of it.
pub(crate) struct Ask {
    paths: Vec<PathBuf>,
    writes: bool,
    run: Run,
    then: Then,
}

impl Ask {
    pub(crate) fn new<T: Send + 'static>(
        paths: Vec<PathBuf>,
        writes: bool,
        run: impl FnOnce() -> io::Result<T> + Send + 'static,
        then: impl FnOnce(io::Result<T>, &mut EventCx) + 'static,
    ) -> Self {
        Self {
            paths,
            writes,
            run: Box::new(move || Box::new(run())),
            then: Box::new(move |outcome, cx| {
                let outcome = outcome.downcast().expect("what `run` returns");
                then(*outcome, cx);
            }),
        }
    }
}

struct Job {
    id: u64,
    paths: Vec<PathBuf>,
    writes: bool,
    /// `None` while a thread is at it.
    run: Option<Run>,
}

impl Job {
    fn waits_for(&self, before: &Self) -> bool {
        let writes = self.writes || before.writes;
        self.paths.iter().any(|path| {
            let mut others = before.paths.iter();
            others.any(|other| {
                let inside = path.starts_with(other) || other.starts_with(path);
                path == other || writes && inside
            })
        })
    }
}

/// In the order they were asked for.
#[derive(Default)]
struct Jobs(Vec<Job>);

impl Jobs {
    fn next(&mut self) -> Option<(u64, Run)> {
        let at = (0..self.0.len()).find(|&at| {
            let (before, job) = (&self.0[..at], &self.0[at]);
            job.run.is_some() && !before.iter().any(|before| job.waits_for(before))
        })?;
        let job = &mut self.0[at];
        Some((job.id, job.run.take()?))
    }
}

#[derive(Default)]
struct Shared {
    jobs: Mutex<Jobs>,
    /// Told when there are other jobs than before.
    changed: Condvar,
}

impl Shared {
    fn jobs(&self) -> MutexGuard<'_, Jobs> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self, finished: &Sender<(u64, Outcome)>, waker: &Waker) {
        let mut jobs = self.jobs();
        loop {
            let Some((id, run)) = jobs.next() else {
                let waited = self.changed.wait(jobs);
                jobs = waited.unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            drop(jobs);
            // Before the next job on the same path may start, so that they arrive in order.
            if finished.send((id, run())).is_err() {
                return;
            }
            waker();
            jobs = self.jobs();
            jobs.0.retain(|job| job.id != id);
            self.changed.notify_all();
        }
    }
}

struct Workers {
    shared: Arc<Shared>,
    done: Receiver<(u64, Outcome)>,
}

impl Workers {
    /// `None` when no thread starts.
    fn new(waker: &Waker) -> Option<Self> {
        let shared = Arc::<Shared>::default();
        let (finished, done) = channel();
        let mut started = false;
        for _ in 0..THREADS {
            let (shared, finished) = (Arc::clone(&shared), finished.clone());
            let waker = Waker::clone(waker);
            let work = move || shared.work(&finished, &waker);
            match thread::Builder::new().name("files".into()).spawn(work) {
                Ok(_) => started = true,
                Err(e) => eprintln!("[lorius] a thread for files: {e}"),
            }
        }
        started.then_some(Self { shared, done })
    }
}

struct Pending {
    window: Weak<Cell<bool>>,
    origin: Option<Place>,
    then: Then,
}

/// What came of an [`Ask`], for its handler.
pub(crate) struct Answer {
    window: Weak<Cell<bool>>,
    /// The node of the handler that asked.
    pub(crate) origin: Option<Place>,
    pub(crate) tell: Box<dyn FnOnce(&mut EventCx)>,
}

impl Answer {
    pub(crate) fn is_for(&self, window: &Token) -> bool {
        self.window.as_ptr() == Rc::as_ptr(window)
    }
}

#[derive(Default)]
struct State {
    waker: OnceCell<Waker>,
    workers: OnceCell<Option<Workers>>,
    pending: RefCell<HashMap<u64, Pending>>,
    /// What was done without a thread.
    done: RefCell<VecDeque<(u64, Outcome)>>,
    next: Cell<u64>,
}

/// Clones refer to the same.
#[derive(Clone, Default)]
pub(crate) struct FileWork(Rc<State>);

impl FileWork {
    /// Has other threads do the work from now on, and `waker` called when
    /// [`receive`](Self::receive) has something. Until then, work is done at once.
    pub(crate) fn start(&self, waker: Waker) {
        let _ = self.0.waker.set(waker);
    }

    fn workers(&self) -> Option<&Workers> {
        let waker = self.0.waker.get()?;
        let workers = self.0.workers.get_or_init(|| Workers::new(waker));
        workers.as_ref()
    }

    pub(crate) fn ask(&self, ask: Ask, window: &Token, origin: Option<Place>) {
        let id = self.0.next.get();
        self.0.next.set(id + 1);
        let pending = Pending {
            window: Rc::downgrade(window),
            origin,
            then: ask.then,
        };
        self.0.pending.borrow_mut().insert(id, pending);
        let Some(workers) = self.workers() else {
            let outcome = (ask.run)();
            self.0.done.borrow_mut().push_back((id, outcome));
            return;
        };
        workers.shared.jobs().0.push(Job {
            id,
            // The same file may be named from the current directory and from the root.
            paths: ask
                .paths
                .into_iter()
                .map(|path| std::path::absolute(&path).unwrap_or(path))
                .collect(),
            writes: ask.writes,
            run: Some(ask.run),
        });
        workers.shared.changed.notify_all();
    }

    pub(crate) fn receive(&self) -> Option<Answer> {
        let done = self.0.done.borrow_mut().pop_front();
        let (id, outcome) = done.or_else(|| {
            let workers = self.0.workers.get()?.as_ref()?;
            workers.done.try_recv().ok()
        })?;
        let pending = self.0.pending.borrow_mut().remove(&id)?;
        let Pending {
            window,
            origin,
            then,
        } = pending;
        Some(Answer {
            window,
            origin,
            tell: Box::new(move |cx| then(outcome, cx)),
        })
    }

    /// Whether something was asked for that has not been answered.
    #[cfg(feature = "automation")]
    pub(crate) fn is_busy(&self) -> bool {
        !self.0.pending.borrow().is_empty()
    }

    /// Waits until everything is written, and drops what was only to be read.
    pub(crate) fn finish(&self) {
        let Some(Some(workers)) = self.0.workers.get() else {
            return;
        };
        let mut jobs = workers.shared.jobs();
        jobs.0.retain(|job| job.writes || job.run.is_none());
        let writes = |jobs: &mut Jobs| jobs.0.iter().any(|job| job.writes);
        drop(workers.shared.changed.wait_while(jobs, writes));
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    fn job(id: u64, path: &str, writes: bool) -> Job {
        Job {
            id,
            paths: vec![path.into()],
            writes,
            run: Some(Box::new(|| Box::new(()))),
        }
    }

    fn started(jobs: &mut Jobs) -> Vec<u64> {
        std::iter::from_fn(|| jobs.next().map(|(id, _)| id)).collect()
    }

    #[test]
    fn work_on_one_path_waits_and_on_others_does_not() {
        let mut jobs = Jobs(vec![
            job(0, "/a/x", false),
            job(1, "/a/x", false),
            job(2, "/a", false),
            job(3, "/a/x", true),
            job(4, "/b", true),
            job(5, "/a", false),
        ]);
        assert_eq!(started(&mut jobs), [0, 2, 4]);
        jobs.0.retain(|job| job.id != 0);
        assert_eq!(started(&mut jobs), [1]);
        jobs.0.retain(|job| job.id > 2);
        assert_eq!(started(&mut jobs), [3]);
        jobs.0.retain(|job| job.id != 3);
        assert_eq!(started(&mut jobs), [5]);
    }

    fn slow(path: &Path, writes: bool, done: &Arc<AtomicUsize>) -> Ask {
        let done = Arc::clone(done);
        let run = move || {
            thread::sleep(Duration::from_millis(20));
            Ok(done.fetch_add(1, Ordering::SeqCst))
        };
        Ask::new(vec![path.into()], writes, run, |_: io::Result<usize>, _| {})
    }

    #[test]
    fn ending_waits_for_all_that_is_written() {
        let (work, window) = (FileWork::default(), Token::default());
        work.start(Arc::new(|| {}));
        let (written, read) = (Arc::default(), Arc::default());
        for _ in 0..3 {
            work.ask(slow(Path::new("/a"), true, &written), &window, None);
            work.ask(slow(Path::new("/a"), false, &read), &window, None);
        }
        work.finish();
        assert_eq!(written.load(Ordering::SeqCst), 3);
        assert_eq!(read.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn what_threads_did_arrives_in_the_order_it_was_asked_for() {
        let (work, window) = (FileWork::default(), Token::default());
        let (woken, wakes) = channel();
        let woken = Mutex::new(woken);
        work.start(Arc::new(move || {
            let _ = woken.lock().expect("the sender").send(());
        }));
        let (order, told) = (Arc::<AtomicUsize>::default(), Rc::new(RefCell::default()));
        for _ in 0..5 {
            let (order, told) = (Arc::clone(&order), Rc::clone(&told));
            let run = move || Ok(order.fetch_add(1, Ordering::SeqCst));
            let then = move |at: io::Result<usize>, _: &mut EventCx| {
                RefCell::<Vec<usize>>::borrow_mut(&told).push(at.expect("a count"));
            };
            let ask = Ask::new(vec!["/a".into()], false, run, then);
            work.ask(ask, &window, None);
        }
        for _ in 0..5 {
            wakes.recv_timeout(Duration::from_secs(5)).expect("a wake");
        }
        while let Some(answer) = work.receive() {
            assert!(answer.is_for(&window));
            (answer.tell)(&mut EventCx::new(None, &window));
        }
        assert_eq!(*told.borrow(), [0, 1, 2, 3, 4]);
    }
}
