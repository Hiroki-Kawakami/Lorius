/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![cfg(any(target_os = "macos", windows))]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lorius_media_interposer::Error;

use common::*;

#[test]
fn reads_committed_grains() {
    let d = data_flow(64, 2);
    let (_domain, _instance, writer, reader) = open(&d);

    assert_eq!(reader.current_index(), None);
    assert!(matches!(
        reader.get_grain_non_blocking(0),
        Err(Error::GrainNotReady(0))
    ));
    write(&writer, 0);
    write(&writer, 5);

    assert_eq!(reader.current_index(), Some(5));
    let grain = reader.get_grain(0, SECOND).unwrap();
    assert_eq!(grain.index(), 0);
    assert_eq!(grain.payload().unwrap().len(), 64);
    assert!(intact(grain.payload().unwrap(), 0));
    assert_eq!(reader.get_latest(SECOND).unwrap().index(), 5);
    assert!(matches!(
        reader.get_grain_non_blocking(3),
        Err(Error::GrainUnavailable(3))
    ));
}

#[test]
fn overwritten_grains_are_unavailable() {
    let d = data_flow(64, 2);
    let (_domain, _instance, writer, reader) = open(&d);
    for index in 0..10 {
        write(&writer, index);
    }
    assert!(matches!(
        reader.get_grain(0, SECOND),
        Err(Error::GrainUnavailable(0))
    ));
    assert!(intact(
        reader.get_grain(9, SECOND).unwrap().payload().unwrap(),
        9
    ));
}

#[test]
fn indexes_increase_and_one_grain_is_open() {
    let d = data_flow(64, 2);
    let (_domain, _instance, writer, _reader) = open(&d);
    let grain = writer.open_grain(3).unwrap();
    assert!(matches!(writer.open_grain(4), Err(Error::GrainAlreadyOpen)));
    drop(grain);
    assert!(matches!(
        writer.open_grain(3),
        Err(Error::IndexNotIncreasing(3))
    ));
    write(&writer, 4);
}

#[test]
fn held_grains_survive_writes_within_max_hold() {
    let d = data_flow(4096, 2);
    let (_domain, _instance, writer, reader) = open(&d);

    for held in (0..200).step_by(2) {
        write(&writer, held);
        let grain = reader.get_grain(held, SECOND).unwrap();
        write(&writer, held + 1);
        assert!(intact(grain.payload().unwrap(), held));
        drop(grain);
    }
    assert!(!reader.is_detached());
}

#[test]
fn readers_wait_for_commits() {
    let d = data_flow(64, 2);
    let (_domain, _instance, writer, reader) = open(&d);

    assert!(matches!(
        reader.get_grain(0, Duration::from_millis(10)),
        Err(Error::Timeout)
    ));
    let writing = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        write(&writer, 0);
        writer
    });
    assert!(intact(
        reader.get_grain(0, SECOND).unwrap().payload().unwrap(),
        0
    ));
    let writer = writing.join().unwrap();

    let closing = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        drop(writer);
    });
    assert!(matches!(
        reader.get_grain(1, SECOND),
        Err(Error::FlowInactive(_))
    ));
    closing.join().unwrap();
}

#[test]
fn closed_flows_take_no_readers() {
    let d = data_flow(64, 2);
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (writer, _) = instance.create_flow_writer(&d).unwrap();
    let old_reader = instance.create_flow_reader(&d.id).unwrap();
    assert!(old_reader.is_active());
    drop(writer);
    assert!(!old_reader.is_active());
    assert!(matches!(
        instance.create_flow_reader(&d.id),
        Err(Error::FlowInactive(_))
    ));
    let (_writer, created) = instance.create_flow_writer(&d).unwrap();
    assert!(!created);
    assert!(instance.create_flow_reader(&d.id).unwrap().is_active());
    assert!(!old_reader.is_active());
}

#[test]
fn reader_entries_are_limited_and_reused() {
    let d = data_flow(64, 2);
    let (_domain, instance, _writer, first) = open(&d);
    let mut readers = vec![first];
    loop {
        match instance.create_flow_reader(&d.id) {
            Ok(reader) => readers.push(reader),
            Err(Error::ReadersFull(_)) => break,
            Err(e) => panic!("{e}"),
        }
    }
    assert_eq!(readers.len(), 64);
    readers.pop();
    assert!(instance.create_flow_reader(&d.id).is_ok());
}

/// Grains the readers check while attached before the writer of
/// `concurrent_readers_never_see_torn_grains` stops.
const CONCURRENT_CHECKS: u64 = 50_000;

/// The writer fills grains from the start, so a grain overwritten while held differs between
/// its first and last bytes. Checking every byte would hold grains past `max_hold` against a
/// writer that never pauses.
fn sampled_intact(payload: &[u8], index: u64) -> bool {
    let mark = index as u8;
    payload[0] == mark && payload[payload.len() / 2] == mark && payload[payload.len() - 1] == mark
}

/// A writer that never waits, against readers that check every grain they hold. A reader
/// detached for holding too long may see torn grains, so only grains checked while attached
/// count.
#[test]
fn concurrent_readers_never_see_torn_grains() {
    let d = data_flow(64 * 1024, 2);
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (writer, _) = instance.create_flow_writer(&d).unwrap();
    let checked = Arc::new(AtomicU64::new(0));
    let done = Arc::new(AtomicBool::new(false));

    let readers: Vec<_> = (0..3)
        .map(|_| {
            let mut reader = instance.create_flow_reader(&d.id).unwrap();
            let instance = domain.instance();
            let id = d.id.clone();
            let checked = Arc::clone(&checked);
            let done = Arc::clone(&done);
            thread::spawn(move || {
                while !done.load(Ordering::SeqCst) {
                    let grain = match reader.get_latest(SECOND) {
                        Ok(grain) => grain,
                        Err(Error::Detached) => {
                            reader = instance.create_flow_reader(&id).unwrap();
                            continue;
                        }
                        Err(e) => panic!("{e}"),
                    };
                    let index = grain.index();
                    let ok = sampled_intact(grain.payload().unwrap(), index);
                    if !reader.is_detached() {
                        assert!(ok, "grain {index} torn");
                        checked.fetch_add(1, Ordering::SeqCst);
                    }
                }
            })
        })
        .collect();

    let started = Instant::now();
    let mut index = 0;
    while checked.load(Ordering::SeqCst) < CONCURRENT_CHECKS
        && !readers.iter().any(|r| r.is_finished())
    {
        assert!(
            started.elapsed() < 30 * SECOND,
            "readers checked too few grains"
        );
        write(&writer, index);
        index += 1;
    }
    done.store(true, Ordering::SeqCst);
    for reader in readers {
        reader.join().unwrap();
    }
}

#[test]
fn a_commit_wakes_every_thread_of_a_reader() {
    const GRAINS: u64 = 40;
    let d = data_flow(64, 4);
    let (_domain, _instance, writer, reader) = open(&d);
    let mut waits = Vec::new();
    for index in 0..GRAINS {
        let woken = thread::scope(|scope| {
            let threads: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        reader.get_grain(index, SECOND).unwrap();
                        Instant::now()
                    })
                })
                .collect();
            thread::sleep(Duration::from_millis(5));
            let committed = Instant::now();
            write(&writer, index);
            let woken = threads.into_iter().map(|thread| thread.join().unwrap());
            woken.max().unwrap().saturating_duration_since(committed)
        });
        waits.push(woken);
    }
    // Threads that nothing wakes notice a grain only when they check for the writer.
    waits.sort();
    let median = waits[waits.len() / 2];
    assert!(median < Duration::from_millis(30), "{median:?}");
}

const CROSS_PROCESS_GRAINS: u64 = 300;

#[test]
fn grains_cross_processes() {
    let d = data_flow(256 * 1024, 8);
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (writer, _) = instance.create_flow_writer(&d).unwrap();

    let mut child = ChildProcess::spawn("cross_process_reader", &domain, &d.id);
    child.wait_for("ready");

    for index in 0..CROSS_PROCESS_GRAINS {
        write(&writer, index);
        thread::sleep(Duration::from_millis(1));
    }
    let output: Vec<String> = child.lines.by_ref().map_while(|line| line.ok()).collect();
    assert!(child.child.wait().unwrap().success());
    let received: u64 = output
        .iter()
        .find_map(|line| line.strip_prefix("received "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(received > 0);
}

/// Run by `grains_cross_processes` in a child process.
#[test]
#[ignore]
fn cross_process_reader() {
    let Some((instance, id)) = child_flow() else {
        return;
    };
    let mut reader = instance.create_flow_reader(&id).unwrap();
    println!("ready");

    let mut next = 0;
    let mut received = 0u64;
    while next < CROSS_PROCESS_GRAINS {
        next = reader
            .current_index()
            .map_or(next, |latest| latest.max(next));
        match reader.get_grain(next, 5 * SECOND) {
            Ok(grain) => {
                let ok = intact(grain.payload().unwrap(), next);
                if !reader.is_detached() {
                    assert!(ok, "grain {next} torn");
                    received += 1;
                }
                next += 1;
            }
            Err(Error::GrainUnavailable(_)) => next = reader.current_index().unwrap() + 1,
            Err(Error::Detached) => reader = instance.create_flow_reader(&id).unwrap(),
            Err(e) => panic!("{e}"),
        }
    }
    println!("received {received}");
}
