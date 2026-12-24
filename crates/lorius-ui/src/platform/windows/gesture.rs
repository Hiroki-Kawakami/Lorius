/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

//! Has an Interaction Context find what a finger turns out to do.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::time::{Duration, Instant};

use lorius_gfx::Point;
use windows::Win32::System::Performance::QueryPerformanceFrequency;
use windows::Win32::UI::Input::Pointer::{
    GetPointerInfoHistory, POINTER_FLAG_DOWN, POINTER_FLAG_UPDATE, POINTER_FLAGS, POINTER_INFO,
};
use windows::Win32::UI::InteractionContext::*;
use windows::core::Result;

use super::dispatch;
use super::window::{from_screen, scale_of};
use crate::platform::{Event, Gesture, Hold, Pointer, PointerKind, WindowEvent, WindowId};

// Values of the properties of a context, for which the bindings have no names.
const OFF: u32 = 0;
const ON: u32 = 1;
const PIXELS: u32 = 1;

struct Followed {
    window: WindowId,
    /// While it is down.
    finger: Option<Finger>,
    gliding: bool,
}

struct Finger {
    /// As the device sent it, but for its times.
    last: POINTER_INFO,
    came: Instant,
    /// What is added to the times of the device, as counts and milliseconds: the context
    /// rejects packets that are not later than those it has.
    late: (u64, u32),
    /// The times of what the context got last.
    fed: (u64, u32),
}

thread_local! {
    static CONTEXT: Cell<Option<HINTERACTIONCONTEXT>> = const { Cell::new(None) };
    static FOLLOWED: RefCell<Option<Followed>> = const { RefCell::new(None) };
    static FOUND: RefCell<Vec<INTERACTION_CONTEXT_OUTPUT>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn found(_: *const c_void, output: *const INTERACTION_CONTEXT_OUTPUT) {
    let output = unsafe { *output };
    FOUND.with_borrow_mut(|found| found.push(output));
}

fn context() -> Result<HINTERACTIONCONTEXT> {
    if let Some(context) = CONTEXT.get() {
        return Ok(context);
    }
    unsafe {
        let context = CreateInteractionContext()?;
        // Otherwise it takes only pointers added to it.
        SetPropertyInteractionContext(context, INTERACTION_CONTEXT_PROPERTY_FILTER_POINTERS, OFF)?;
        let units = INTERACTION_CONTEXT_PROPERTY_MEASUREMENT_UNITS;
        SetPropertyInteractionContext(context, units, PIXELS)?;
        RegisterOutputCallbackInteractionContext(context, Some(found), None)?;
        CONTEXT.set(Some(context));
        Ok(context)
    }
}

fn configure(context: HINTERACTIONCONTEXT, hold: Hold) -> Result<()> {
    let enable = |id, flags| INTERACTION_CONTEXT_CONFIGURATION {
        interactionId: id,
        enable: flags,
    };
    let slide = INTERACTION_CONFIGURATION_FLAG_MANIPULATION
        | INTERACTION_CONFIGURATION_FLAG_MANIPULATION_TRANSLATION_X
        | INTERACTION_CONFIGURATION_FLAG_MANIPULATION_TRANSLATION_Y
        | INTERACTION_CONFIGURATION_FLAG_MANIPULATION_TRANSLATION_INERTIA;
    let none = INTERACTION_CONFIGURATION_FLAG_NONE;
    let (held, secondary, feedback) = match hold {
        Hold::Nothing => (none, none, OFF),
        Hold::Selects => (INTERACTION_CONFIGURATION_FLAG_HOLD, none, OFF),
        Hold::SecondaryTap => (
            INTERACTION_CONFIGURATION_FLAG_HOLD,
            INTERACTION_CONFIGURATION_FLAG_SECONDARY_TAP,
            ON,
        ),
    };
    let all = [
        enable(INTERACTION_ID_MANIPULATION, slide),
        enable(INTERACTION_ID_HOLD, held),
        enable(INTERACTION_ID_SECONDARY_TAP, secondary),
    ];
    unsafe {
        // It takes no changes while it follows a finger or glides.
        StopInteractionContext(context)?;
        SetInteractionConfigurationInteractionContext(context, &all)?;
        SetPropertyInteractionContext(
            context,
            INTERACTION_CONTEXT_PROPERTY_INTERACTION_UI_FEEDBACK,
            feedback,
        )
    }
}

fn feed(packets: &[POINTER_INFO]) -> Result<()> {
    let context = context()?;
    unsafe {
        BufferPointerPacketsInteractionContext(context, packets)?;
        ProcessBufferedPacketsInteractionContext(context)
    }
}

/// Follows the finger of `down` in `window`. Returns false when that cannot be done.
pub(super) fn follow(window: WindowId, down: POINTER_INFO, hold: Hold) -> bool {
    FOLLOWED.set(None);
    let started = context()
        .and_then(|context| configure(context, hold))
        .and_then(|()| feed(&[down]));
    FOUND.take();
    if let Err(e) = started {
        eprintln!("[lorius] following a finger: {e}");
        return false;
    }
    FOLLOWED.set(Some(Followed {
        window,
        finger: Some(Finger::new(down)),
        gliding: false,
    }));
    true
}

/// Takes what the pointer of `info` did, unless it is not the finger that is followed.
pub(super) fn moved(info: &POINTER_INFO) {
    if !is_followed(info) {
        return;
    }
    let mut count = info.historyCount.max(1);
    let mut history = vec![POINTER_INFO::default(); count as usize];
    let got =
        unsafe { GetPointerInfoHistory(info.pointerId, &mut count, Some(history.as_mut_ptr())) };
    history.truncate(count as usize);
    if got.is_err() || history.is_empty() {
        history = vec![*info];
    }
    with_finger(|finger| finger.take(&mut history));
    take(&history);
}

pub(super) fn lifted(info: &POINTER_INFO) {
    if !is_followed(info) {
        return;
    }
    let mut last = [*info];
    with_finger(|finger| finger.take(&mut last));
    take(&last);
    FOLLOWED.with_borrow_mut(|followed| {
        if let Some(followed) = followed {
            followed.finger = None;
        }
    });
    let glides = FOLLOWED.with_borrow(|followed| followed.as_ref().is_some_and(|f| f.gliding));
    if !glides {
        FOLLOWED.set(None);
    }
}

pub(super) fn cancelled(info: &POINTER_INFO) {
    if is_followed(info) {
        stop();
    }
}

fn is_followed(info: &POINTER_INFO) -> bool {
    FOLLOWED.with_borrow(|followed| {
        let finger = followed.as_ref().and_then(|f| f.finger.as_ref());
        finger.is_some_and(|finger| finger.last.pointerId == info.pointerId)
    })
}

fn take(packets: &[POINTER_INFO]) {
    let Err(e) = feed(packets) else {
        tell();
        return;
    };
    eprintln!("[lorius] following a finger: {e}");
    let followed = FOLLOWED.take();
    // What it found so far, such as a long press, would never end.
    stop();
    if let Some((window, finger)) = followed.and_then(|f| Some((f.window, f.finger?))) {
        let pointer = Pointer {
            kind: PointerKind::Touch,
            id: u64::from(finger.last.pointerId),
            position: from_screen(window, finger.last.ptPixelLocation),
        };
        let event = WindowEvent::PointerCancelled(pointer);
        dispatch(Event::Window { window, event });
    }
}

/// Stops following, gliding too.
pub(super) fn stop() {
    FOLLOWED.set(None);
    if let Some(context) = CONTEXT.get() {
        let _ = unsafe { StopInteractionContext(context) };
    }
    FOUND.take();
}

pub(super) fn end() {
    stop();
    if let Some(context) = CONTEXT.take() {
        let _ = unsafe { DestroyInteractionContext(context) };
    }
}

/// Goes on gliding, and notices a finger that is held. To be called for each refresh of the
/// display.
pub(super) fn tick() {
    if FOLLOWED.with_borrow(|followed| followed.is_none()) {
        return;
    }
    match with_finger(Finger::repeat) {
        Some(Some(again)) => take(&[again]),
        Some(None) => {}
        None => {
            if let Some(context) = CONTEXT.get() {
                let _ = unsafe { ProcessInertiaInteractionContext(context) };
            }
            tell();
        }
    }
}

impl Finger {
    fn new(down: POINTER_INFO) -> Self {
        Self {
            last: down,
            came: Instant::now(),
            late: (0, 0),
            fed: (down.PerformanceCount, down.dwTime),
        }
    }

    /// Takes `packets` of the device, the latest first, and puts their times after all that
    /// the context has.
    fn take(&mut self, packets: &mut [POINTER_INFO]) {
        for packet in packets.iter_mut().rev() {
            let count = packet.PerformanceCount + self.late.0;
            self.late.0 += (self.fed.0 + 1).saturating_sub(count);
            let time = packet.dwTime.wrapping_add(self.late.1);
            let behind = self.fed.1.wrapping_sub(time) as i32;
            self.late.1 = self.late.1.wrapping_add(behind.max(0) as u32);
            packet.PerformanceCount += self.late.0;
            packet.dwTime = packet.dwTime.wrapping_add(self.late.1);
            self.fed = (packet.PerformanceCount, packet.dwTime);
        }
        if let Some(latest) = packets.first() {
            self.last = *latest;
            self.came = Instant::now();
        }
    }

    /// The last packet once more if the finger rests: the context has no clock of its own, and
    /// not every device goes on sending while nothing moves.
    fn repeat(&mut self) -> Option<POINTER_INFO> {
        const RESTS: Duration = Duration::from_millis(50);
        /// Before now, so that what the device sends next is still later.
        const EARLIER: Duration = Duration::from_millis(30);
        let since = self.came.elapsed();
        if since < RESTS {
            return None;
        }
        let since = since - EARLIER;
        let mut frequency = 0;
        unsafe { QueryPerformanceFrequency(&mut frequency) }.ok()?;
        let mut again = self.last;
        again.pointerFlags = POINTER_FLAGS(again.pointerFlags.0 & !POINTER_FLAG_DOWN.0);
        again.pointerFlags |= POINTER_FLAG_UPDATE;
        // From when the device sent it, which can be long before it came.
        again.PerformanceCount += (frequency as f64 * since.as_secs_f64()) as u64;
        again.dwTime = again.dwTime.wrapping_add(since.as_millis() as u32);
        again.historyCount = 1;
        if again.PerformanceCount <= self.fed.0 {
            return None;
        }
        self.fed = (again.PerformanceCount, again.dwTime);
        Some(again)
    }
}

/// Runs `with` on the finger that is followed.
fn with_finger<T>(with: impl FnOnce(&mut Finger) -> T) -> Option<T> {
    FOLLOWED.with_borrow_mut(|followed| followed.as_mut()?.finger.as_mut().map(with))
}

/// Sends the app what was found.
fn tell() {
    for output in FOUND.take() {
        let Some((window, gliding)) =
            FOLLOWED.with_borrow(|f| f.as_ref().map(|f| (f.window, f.gliding)))
        else {
            return;
        };
        let gestures = gestures_of(&output, gliding, scale_of(window));
        if gestures.contains(&Some(Gesture::SlideEnd(None))) {
            FOLLOWED.with_borrow_mut(|followed| {
                if let Some(followed) = followed {
                    followed.gliding = true;
                }
            });
        }
        if gestures.contains(&Some(Gesture::GlideEnd)) {
            FOLLOWED.set(None);
        }
        for gesture in gestures.into_iter().flatten() {
            let event = WindowEvent::Gesture(gesture);
            dispatch(Event::Window { window, event });
        }
    }
}

fn gestures_of(
    output: &INTERACTION_CONTEXT_OUTPUT,
    gliding: bool,
    scale: f32,
) -> [Option<Gesture>; 2] {
    let is = |flag| output.interactionFlags.contains(flag);
    match output.interactionId {
        INTERACTION_ID_HOLD if is(INTERACTION_FLAG_BEGIN) => [Some(Gesture::Hold), None],
        INTERACTION_ID_SECONDARY_TAP => [Some(Gesture::SecondaryTap), None],
        INTERACTION_ID_MANIPULATION => {
            let delta = unsafe { output.arguments.manipulation.delta };
            let by = Point {
                x: delta.translationX / scale,
                y: delta.translationY / scale,
            };
            let moves = by != Point::default();
            if is(INTERACTION_FLAG_INERTIA) {
                let starts = (!gliding).then_some(Gesture::SlideEnd(None));
                let goes_on = if is(INTERACTION_FLAG_END) {
                    Some(Gesture::GlideEnd)
                } else {
                    moves.then_some(Gesture::Glide(by))
                };
                [starts, goes_on]
            } else if is(INTERACTION_FLAG_END) {
                [Some(Gesture::SlideEnd(Some(Point::default()))), None]
            } else {
                let starts = is(INTERACTION_FLAG_BEGIN).then_some(Gesture::SlideStart);
                [starts, moves.then_some(Gesture::Slide(by))]
            }
        }
        _ => [None, None],
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use windows::Win32::Foundation::{HANDLE, POINT};
    use windows::Win32::System::Performance::QueryPerformanceCounter;
    use windows::Win32::UI::Controls::*;
    use windows::Win32::UI::Input::Pointer::*;
    use windows::Win32::UI::WindowsAndMessaging::PT_TOUCH;

    use super::*;

    fn output(id: INTERACTION_ID, flags: INTERACTION_FLAGS, y: f32) -> INTERACTION_CONTEXT_OUTPUT {
        let mut output = INTERACTION_CONTEXT_OUTPUT {
            interactionId: id,
            interactionFlags: flags,
            ..Default::default()
        };
        output.arguments.manipulation.delta.translationY = y;
        output
    }

    /// A packet of a finger at `y` now, as if from `device`.
    fn packet(device: HANDLE, y: i32, flags: POINTER_FLAGS) -> POINTER_INFO {
        let mut now = 0;
        unsafe { QueryPerformanceCounter(&mut now) }.unwrap();
        let at = |y| POINT { x: 500, y };
        POINTER_INFO {
            pointerType: PT_TOUCH,
            pointerId: 7,
            sourceDevice: device,
            pointerFlags: flags,
            ptPixelLocation: at(y),
            ptPixelLocationRaw: at(y),
            ptHimetricLocation: at(y * 26),
            ptHimetricLocationRaw: at(y * 26),
            PerformanceCount: now as u64,
            historyCount: 1,
            ..Default::default()
        }
    }

    fn rest(time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            tick();
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    #[test]
    fn a_context_finds_long_presses_and_flicks() {
        // It takes packets only of a device there is; nothing is sent through this one.
        let made = unsafe { CreateSyntheticPointerDevice(PT_TOUCH, 1, POINTER_FEEDBACK_NONE) };
        let mut count = 8;
        let mut devices = [POINTER_DEVICE_INFO::default(); 8];
        let got = unsafe { GetPointerDevices(&mut count, Some(devices.as_mut_ptr())) };
        let touches = |d: &&POINTER_DEVICE_INFO| d.pointerDeviceType == POINTER_DEVICE_TYPE_TOUCH;
        let Some(device) = devices.iter().find(touches).filter(|_| got.is_ok()) else {
            eprintln!("skipped: no touch device can be made here");
            return;
        };
        let device = device.device;
        let sent = Rc::<RefCell<Vec<Gesture>>>::default();
        let log = sent.clone();
        let cancelled = Rc::<Cell<u32>>::default();
        let cancels = cancelled.clone();
        crate::platform::queue::set_handler(move |_, event| {
            let Event::Window { event, .. } = event else {
                return;
            };
            match event {
                WindowEvent::Gesture(gesture) => log.borrow_mut().push(gesture),
                WindowEvent::PointerCancelled(_) => cancels.set(cancels.get() + 1),
                _ => {}
            }
        });
        let touching = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_PRIMARY;
        let down = || packet(device, 500, touching | POINTER_FLAG_DOWN);
        let window = WindowId(0);

        assert!(follow(window, down(), Hold::SecondaryTap));
        rest(Duration::from_millis(900));
        assert_eq!(sent.take(), [Gesture::Hold]);
        lifted(&packet(device, 500, POINTER_FLAG_UP));
        assert_eq!(sent.take(), [Gesture::SecondaryTap]);

        // The device sent that it lifted long before that came.
        let mut frequency = 0;
        unsafe { QueryPerformanceFrequency(&mut frequency) }.unwrap();
        assert!(follow(window, down(), Hold::SecondaryTap));
        rest(Duration::from_millis(900));
        let mut up = packet(device, 500, POINTER_FLAG_UP);
        up.PerformanceCount -= frequency as u64 / 4;
        lifted(&up);
        assert_eq!(sent.take(), [Gesture::Hold, Gesture::SecondaryTap]);
        assert_eq!(cancelled.get(), 0);

        // One the context rejects ends it all.
        assert!(follow(window, down(), Hold::SecondaryTap));
        rest(Duration::from_millis(900));
        lifted(&packet(HANDLE::default(), 500, POINTER_FLAG_UP));
        assert_eq!((sent.take(), cancelled.get()), (vec![Gesture::Hold], 1));

        assert!(follow(window, down(), Hold::Nothing));
        rest(Duration::from_millis(900));
        lifted(&packet(device, 500, POINTER_FLAG_UP));
        assert_eq!(sent.take(), []);

        assert!(follow(window, down(), Hold::Nothing));
        for step in 1..8 {
            std::thread::sleep(Duration::from_millis(10));
            moved(&packet(
                device,
                500 + step * 12,
                touching | POINTER_FLAG_UPDATE,
            ));
        }
        lifted(&packet(device, 584, POINTER_FLAG_UP));
        let slid = sent.take();
        assert_eq!(slid.first(), Some(&Gesture::SlideStart));
        assert_eq!(slid.last(), Some(&Gesture::SlideEnd(None)));
        rest(Duration::from_millis(100));
        assert!(matches!(sent.take()[..], [Gesture::Glide(by), ..] if by.y > 0.0));
        stop();
        rest(Duration::from_millis(50));
        assert_eq!(sent.take(), []);
        end();
        if let Ok(made) = made {
            unsafe { DestroySyntheticPointerDevice(made) };
        }
    }

    #[test]
    fn manipulations_slide_then_glide() {
        let slide = |flags, y, gliding| {
            gestures_of(&output(INTERACTION_ID_MANIPULATION, flags, y), gliding, 2.0)
        };
        let by = |y| Point { x: 0.0, y };
        assert_eq!(
            slide(INTERACTION_FLAG_BEGIN, 4.0, false),
            [Some(Gesture::SlideStart), Some(Gesture::Slide(by(2.0)))]
        );
        assert_eq!(
            slide(INTERACTION_FLAG_NONE, 6.0, false),
            [None, Some(Gesture::Slide(by(3.0)))]
        );
        assert_eq!(
            slide(INTERACTION_FLAG_INERTIA, 0.0, false),
            [Some(Gesture::SlideEnd(None)), None]
        );
        assert_eq!(
            slide(INTERACTION_FLAG_INERTIA, 8.0, true),
            [None, Some(Gesture::Glide(by(4.0)))]
        );
        assert_eq!(
            slide(INTERACTION_FLAG_INERTIA | INTERACTION_FLAG_END, 0.0, true),
            [None, Some(Gesture::GlideEnd)]
        );
    }

    #[test]
    fn a_hold_that_ends_is_not_another() {
        let hold = |flags| gestures_of(&output(INTERACTION_ID_HOLD, flags, 0.0), false, 1.0)[0];
        assert_eq!(hold(INTERACTION_FLAG_BEGIN), Some(Gesture::Hold));
        assert_eq!(hold(INTERACTION_FLAG_END), None);
        assert_eq!(hold(INTERACTION_FLAG_END | INTERACTION_FLAG_CANCEL), None);
    }
}
