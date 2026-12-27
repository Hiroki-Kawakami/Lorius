/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

#![cfg(any(target_os = "macos", windows))]

mod common;

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lorius_media_interposer::{Error, FlowDefinition, FlowReader};

use common::*;

const HANG: Duration = Duration::from_secs(30);

#[test]
fn a_reader_holding_past_max_hold_is_detached() {
    let d = data_flow(64, 2);
    let (_domain, instance, writer, slow) = open(&d);
    let prompt = instance.create_flow_reader(&d.id).unwrap();

    write(&writer, 0);
    let held = slow.get_grain(0, SECOND).unwrap();
    for index in 1..=2 {
        write(&writer, index);
        prompt.get_grain(index, SECOND).unwrap();
    }
    assert!(!slow.is_detached());
    assert!(intact(held.payload().unwrap(), 0));

    write(&writer, 3);
    assert!(slow.is_detached());
    assert!(!prompt.is_detached());
    assert!(matches!(slow.get_grain(3, SECOND), Err(Error::Detached)));
    assert!(intact(
        prompt.get_grain(3, SECOND).unwrap().payload().unwrap(),
        3
    ));

    drop(held);
    let reopened = instance.create_flow_reader(&d.id).unwrap();
    assert!(intact(
        reopened.get_grain(3, SECOND).unwrap().payload().unwrap(),
        3
    ));
}

#[test]
fn entries_of_killed_readers_are_reclaimed() {
    let d = data_flow(64, 2);
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (writer, _) = instance.create_flow_writer(&d).unwrap();
    write(&writer, 0);
    let mut readers: Vec<_> = (0..63)
        .map(|_| instance.create_flow_reader(&d.id).unwrap())
        .collect();

    let mut child = ChildProcess::spawn("holding_reader", &domain, &d.id);
    child.wait_for("holding");
    assert!(matches!(
        instance.create_flow_reader(&d.id),
        Err(Error::ReadersFull(_))
    ));
    child.kill();

    for index in 1..10 {
        write(&writer, index);
    }
    assert!(readers.iter().all(|r| !r.is_detached()));
    readers.push(instance.create_flow_reader(&d.id).unwrap());
    assert!(intact(
        readers[63].get_grain(9, SECOND).unwrap().payload().unwrap(),
        9
    ));
}

#[test]
fn garbage_is_collected_under_a_reader_still_open() {
    let d = data_flow(4096, 2);
    let (domain, instance, writer, reader) = open(&d);
    write(&writer, 0);
    let grain = reader.get_grain(0, SECOND).unwrap();
    drop(writer);
    instance.garbage_collect_flows().unwrap();
    assert_eq!(std::fs::read_dir(&domain.0).unwrap().count(), 0);
    assert!(intact(grain.payload().unwrap(), 0));

    let (writer, created) = instance.create_flow_writer(&d).unwrap();
    assert!(created);
    write(&writer, 1);
    let new_reader = instance.create_flow_reader(&d.id).unwrap();
    assert!(intact(
        new_reader.get_grain(1, SECOND).unwrap().payload().unwrap(),
        1
    ));
    assert!(intact(grain.payload().unwrap(), 0));
}

#[test]
fn what_is_dropped_is_free_at_once_while_processes_start() {
    let done = AtomicBool::new(false);
    let start_processes = || {
        while !done.load(Ordering::Relaxed) {
            let mut command = Command::new(std::env::current_exe().unwrap());
            let status = command.arg("--list").stdout(Stdio::null()).status();
            assert!(status.unwrap().success());
        }
    };
    let drop_and_look = || {
        let d = data_flow(64, 2);
        let (domain, instance, writer, reader) = open(&d);
        let others: Vec<_> = (1..64)
            .map(|_| instance.create_flow_reader(&d.id).unwrap())
            .collect();
        let mut first = Some(reader);
        let mut busy = [0; 3];
        for _ in 0..1000 {
            first = None;
            match instance.create_flow_reader(&d.id) {
                Ok(reader) => first = Some(reader),
                Err(Error::ReadersFull(_)) => busy[0] += 1,
                Err(e) => panic!("{e}"),
            }
        }
        drop((first, others, writer));
        for _ in 0..300 {
            drop(instance.create_flow_writer(&d).unwrap());
            busy[1] += usize::from(instance.is_flow_active(&d.id).unwrap());
            drop(instance.create_flow_writer(&d).unwrap());
            instance.garbage_collect_flows().unwrap();
            busy[2] += usize::from(std::fs::read_dir(&domain.0).unwrap().count() > 0);
        }
        busy
    };
    let busy = thread::scope(|scope| {
        scope.spawn(start_processes);
        let looking = scope.spawn(drop_and_look);
        let busy = looking.join();
        done.store(true, Ordering::Relaxed);
        busy
    });
    assert_eq!(busy.unwrap(), [0; 3]);
}

/// Run by `entries_of_killed_readers_are_reclaimed` in a child process: holds grain 0 until
/// killed.
#[test]
#[ignore]
fn holding_reader() {
    let Some((instance, id)) = child_flow() else {
        return;
    };
    let reader = instance.create_flow_reader(&id).unwrap();
    let _grain = reader.get_grain(0, SECOND).unwrap();
    println!("holding");
    thread::sleep(HANG);
}

/// Starts a child that writes grain 0, opens grain 1 and hangs, and returns it with a reader
/// that has seen grain 0.
fn killable_writer(domain: &TempDomain, d: &FlowDefinition) -> (ChildProcess, FlowReader) {
    let instance = domain.instance();
    drop(instance.create_flow_writer(d).unwrap());
    let mut child = ChildProcess::spawn("hanging_writer", domain, &d.id);
    child.wait_for("written");
    let reader = instance.create_flow_reader(&d.id).unwrap();
    assert!(intact(
        reader.get_grain(0, SECOND).unwrap().payload().unwrap(),
        0
    ));
    assert!(matches!(
        reader.get_grain_non_blocking(1),
        Err(Error::GrainNotReady(1))
    ));
    (child, reader)
}

#[test]
fn waiting_readers_learn_that_a_killed_writer_is_gone() {
    let d = data_flow(64, 2);
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (child, reader) = killable_writer(&domain, &d);

    let waiting = thread::spawn(move || {
        let started = Instant::now();
        let result = reader.get_grain(1, 10 * SECOND);
        (result.map(|_| ()), started.elapsed())
    });
    thread::sleep(Duration::from_millis(50));
    child.kill();
    let (result, waited) = waiting.join().unwrap();
    assert!(matches!(result, Err(Error::FlowInactive(_))));
    assert!(waited < 2 * SECOND, "waited {waited:?}");

    assert!(!instance.is_flow_active(&d.id).unwrap());
    assert!(matches!(
        instance.create_flow_reader(&d.id),
        Err(Error::FlowInactive(_))
    ));
}

#[test]
fn a_new_writer_replaces_a_killed_one() {
    let d = data_flow(64, 2);
    let domain = TempDomain::new();
    let instance = domain.instance();
    let (child, old_reader) = killable_writer(&domain, &d);
    assert!(old_reader.is_active());
    child.kill();
    assert!(!old_reader.is_active());

    let (writer, created) = instance.create_flow_writer(&d).unwrap();
    assert!(!created);
    let started = Instant::now();
    assert!(matches!(
        old_reader.get_grain(1, 10 * SECOND),
        Err(Error::FlowInactive(_))
    ));
    assert!(started.elapsed() < 2 * SECOND);

    let reader = instance.create_flow_reader(&d.id).unwrap();
    assert_eq!(reader.current_index(), None);
    write(&writer, 0);
    assert!(intact(
        reader.get_grain(0, SECOND).unwrap().payload().unwrap(),
        0
    ));
}

/// Run by the killed-writer tests in a child process: writes grain 0, leaves grain 1 open and
/// hangs until killed.
#[test]
#[ignore]
fn hanging_writer() {
    let Some((instance, id)) = child_flow() else {
        return;
    };
    let definition = instance.flow_definition(&id).unwrap();
    let (writer, _) = instance.create_flow_writer(&definition).unwrap();
    write(&writer, 0);
    let _open = writer.open_grain(1).unwrap();
    println!("written");
    thread::sleep(HANG);
}
