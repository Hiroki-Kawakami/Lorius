/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::{Player, constant, render_at};
use crate::{
    Buffer, Device, DeviceId, Error, Gain, Graph, HostTime, Inputs, Node, ProcessCx, Shape, State,
    source,
};

#[test]
fn nothing_connected_is_silent() {
    let mut player = Player::new(2);
    assert_eq!(player.render(700), vec![0.0; 1400]);
}

#[test]
fn what_is_connected_to_the_output_adds_up() {
    let mut player = Player::new(2);
    player.play(constant([0.25]));
    player.play(constant([0.125, 0.5]));
    assert_eq!(player.render(1200), [0.375, 0.75].repeat(1200));
}

#[test]
fn nodes_run_after_their_inputs_whatever_the_order_they_were_added_in() {
    let mut player = Player::new(1);
    let edited = player.section.edit(|g| {
        let output = g.output();
        let (last, _) = Gain::new(0.5);
        let last = g.add(last);
        let (first, _) = Gain::new(0.5);
        let first = g.add(first);
        let start = g.add(constant([1.0]));
        g.connect(last, output);
        g.connect(first, last);
        g.connect(start, first);
    });
    edited.unwrap();
    assert_eq!(player.render(10), [0.25; 10]);
}

#[test]
fn a_node_keeps_going_while_others_are_changed() {
    let mut player = Player::new(1);
    let mut next = 0.0;
    player.play(source(1, move |_, buffer| {
        for sample in buffer.channel_mut(0) {
            *sample = next;
            next += 1.0;
        }
    }));
    let mut made = player.render(600);
    let other = player.play(constant([0.0]));
    made.extend(player.render(600));
    player.section.edit(|g| g.remove(other)).unwrap();
    made.extend(player.render(600));
    let expected: Vec<f32> = (0..1800).map(|i| i as f32).collect();
    assert_eq!(made, expected);
}

#[test]
fn an_edit_with_an_error_changes_nothing() {
    let mut player = Player::new(1);
    let node = player.play(constant([0.5]));
    let other = Player::new(1);
    let foreign = other.play(constant([1.0]));

    let edited = player.section.edit(|g| {
        g.remove(node);
        let output = g.output();
        g.connect(foreign, output);
    });
    assert!(matches!(edited, Err(Error::NotInSection(id)) if id == foreign));

    let edited = player.section.edit(|g| {
        let (gain, _) = Gain::new(1.0);
        let gain = g.add(gain);
        let second = g.add(constant([1.0]));
        g.connect(node, gain);
        g.connect(second, gain);
    });
    assert!(matches!(edited, Err(Error::TooManyInputs(_))));

    let edited = player.section.edit(|g| {
        let (a, b) = (Gain::new(1.0).0, Gain::new(1.0).0);
        let (a, b) = (g.add(a), g.add(b));
        g.connect(a, b);
        g.connect(b, a);
    });
    assert!(matches!(edited, Err(Error::Cycle)));

    let edited = player.section.edit(|g| g.input());
    assert!(matches!(edited, Err(Error::NoSuchEnd(_))));
    let edited = player.section.edit(|g| g.add(source(65, |_, _| {})));
    assert!(matches!(edited, Err(Error::InvalidConfig(_))));
    assert_eq!(player.render(4), [0.5; 4]);
}

/// Counts drops on the thread that is for them.
struct Dropped(Arc<AtomicU32>);

impl Node for Dropped {
    fn shape(&self) -> Shape {
        Shape::source(1)
    }

    fn process(&mut self, _: &ProcessCx, _: &Inputs, _: &mut Buffer) {}
}

impl Drop for Dropped {
    fn drop(&mut self) {
        if thread::current().name() == Some("lorius-audio") {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[test]
fn removed_nodes_are_dropped_on_another_thread() {
    let mut player = Player::new(1);
    let dropped = Arc::new(AtomicU32::new(0));
    let node = player.play(Dropped(Arc::clone(&dropped)));
    player.render(10);
    player.section.edit(|g| g.remove(node)).unwrap();
    // The render checks that it does not free.
    player.render(10);
    let end = Instant::now() + Duration::from_secs(5);
    while dropped.load(Ordering::Relaxed) == 0 && Instant::now() < end {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(dropped.load(Ordering::Relaxed), 1);
}

#[test]
fn a_section_can_be_edited_while_it_is_rendered() {
    let Player {
        graph,
        section,
        mut offline,
        ..
    } = Player::new(1);
    let rendering = thread::spawn(move || {
        let mut output = [0.0; 64];
        for block in 0..20_000 {
            render_at(&mut offline, &mut output, HostTime::from_nanos(block));
            for sample in output {
                assert!(sample == 0.0 || sample == 1.0, "{sample}");
            }
        }
    });
    let mut last = None;
    while !rendering.is_finished() {
        let edited = section.edit(|g| {
            if let Some(last) = last {
                g.remove(last);
            }
            let (node, output) = (g.add(constant([1.0])), g.output());
            g.connect(node, output);
            node
        });
        last = Some(edited.unwrap());
        thread::sleep(Duration::from_micros(50));
    }
    rendering.join().unwrap();
    drop(graph);
    assert!(matches!(section.edit(|_| {}), Err(Error::Closed)));
}

#[test]
fn a_section_without_its_device_goes_on_by_a_timer() {
    let graph = Graph::new().unwrap();
    let nowhere = Device::Id(DeviceId::from("there is no such device".to_owned()));
    let section = graph.output(nowhere).unwrap();
    assert_eq!(section.state(), State::NoDevice);
    assert_eq!(section.device(), None);
    let frames = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&frames);
    let started = Instant::now();
    let edited = section.edit(|g| {
        let node = g.add(source(1, move |_, buffer| {
            counted.fetch_add(buffer.frames() as u32, Ordering::Relaxed);
        }));
        let output = g.output();
        g.connect(node, output);
    });
    edited.unwrap();
    thread::sleep(Duration::from_millis(300));
    let passed = started.elapsed().as_secs_f64();
    let made = f64::from(frames.load(Ordering::Relaxed)) / 48_000.0;
    assert!((made - passed).abs() < 0.1, "{made} s in {passed} s");

    section.stop();
    assert_eq!(section.state(), State::Stopped);
    let stopped = frames.load(Ordering::Relaxed);
    thread::sleep(Duration::from_millis(50));
    assert_eq!(frames.load(Ordering::Relaxed), stopped);
    section.start().unwrap();
    thread::sleep(Duration::from_millis(100));
    assert!(frames.load(Ordering::Relaxed) > stopped);
    graph.remove(&section);
    assert!(matches!(section.start(), Err(Error::Closed)));
}
