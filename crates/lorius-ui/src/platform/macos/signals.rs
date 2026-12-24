/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::ffi::c_int;
use std::thread;

use super::{dispatch, on_main};
use crate::platform::Event;

const SIG_BLOCK: c_int = 1;
const SIG_DFL: usize = 0;
const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;

type SigSet = u32;

unsafe extern "C" {
    fn signal(signo: c_int, handler: usize) -> usize;
    fn sigemptyset(set: *mut SigSet) -> c_int;
    fn sigaddset(set: *mut SigSet, signo: c_int) -> c_int;
    fn pthread_sigmask(how: c_int, set: *const SigSet, old: *mut SigSet) -> c_int;
    fn sigwait(set: *const SigSet, sig: *mut c_int) -> c_int;
}

/// Has SIGINT and SIGTERM quit the app as it quits by itself; a second one ends it at once.
///
/// Threads inherit the mask, so this runs before any thread of the app starts: a signal that
/// some thread does not block ends the process before the waiting thread sees it. Shells start
/// background processes with SIGINT ignored, and ignored signals never become pending, so the
/// default action is restored once they are blocked.
pub(super) fn quit_on_signals() {
    let mut set = 0;
    let result = unsafe {
        sigemptyset(&mut set);
        sigaddset(&mut set, SIGINT);
        sigaddset(&mut set, SIGTERM);
        pthread_sigmask(SIG_BLOCK, &set, std::ptr::null_mut())
    };
    if result != 0 {
        eprintln!("[lorius] blocking signals failed: {result}");
        return;
    }
    unsafe {
        signal(SIGINT, SIG_DFL);
        signal(SIGTERM, SIG_DFL);
    }
    thread::spawn(move || {
        let mut asked = false;
        loop {
            let mut signo = 0;
            if unsafe { sigwait(&set, &mut signo) } != 0 {
                continue;
            }
            if std::mem::replace(&mut asked, true) {
                eprintln!("[lorius] signal {signo} again, exiting now");
                std::process::exit(1);
            }
            on_main(|mtm| dispatch(mtm, Event::QuitRequested { ask: false }));
        }
    });
}
