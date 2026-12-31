# lorius-audio

Plays, mixes and records sound through the audio devices of the system. An app puts nodes together into a graph and changes it while it plays. macOS and Windows are implemented; elsewhere there are no devices, and sections run by a timer.

It stands on its own, without a window. `lorius` brings it as `lorius::audio` with the feature `audio`. With the feature `media-interposer` it plays and writes the audio flows of [lorius-media-interposer](media-interposer.md).

## Start

```rust
use lorius::audio::*;

let graph = Graph::new()?;
let output = graph.output(Device::Default)?;
let (gain, volume) = Gain::new(1.0);
let (mut writer, music) = fifo(2, 44_100, Duration::from_secs(1))?;
output.edit(|g| {
    let music = g.add(music);
    let gain = g.add_after(music, gain);
    g.connect(gain, g.output());
})?;
volume.fade_to(0.5, Duration::from_millis(200));
writer.write_all(&samples, Duration::from_secs(10))?;
```

The sound ends when the `Graph` is dropped.

## Concepts

| Term | Meaning |
|---|---|
| node | Makes, changes or takes sound |
| section | Nodes that run on the clock of one device, in one block after another |
| graph | One or more sections that end together |
| bridge | Two nodes that take sound from one section to another |
| control | Changes a node from any thread, as `GainControl` for a `Gain` |

- Samples are `f32`, with -1 to 1 for full scale. They may go beyond on the way; the system limits what goes to the device.
- Sound is pulled: the device asks for a block, and each node makes it from what its inputs made.
- A section has one rate, which the app chooses. Sound of another rate is converted where it enters, in the source, and the system converts between the section and its device.

## Sections

- `Graph::output` and `Graph::input` make a section for a device. A `StreamConfig` tells its channels and rate, which are stereo and 48 kHz unless told otherwise.
- `Device::Default` is what the user chose in the settings of the system. The section moves along when they choose another. `Device::id` is one device alone, as `devices` lists them.
- While the device is not there, `Section::state` is `NoDevice` and the nodes go on by a timer, without being heard. The section goes on when the device comes back.
- `stop` lets go of the device and `start` takes it again. Nodes keep what they have.
- Channels go to those of the device with the same number. A single one goes to all, and all go to a single one in equal parts.
- Devices are shared with other apps. The volume the system has for the app is left to the user; an app changes its own with a `Gain`.
- `Graph::offline` makes a section without a device, whose output is made as fast as it is asked for: for tests, or for a file.

On macOS an input needs `NSMicrophoneUsageDescription` in the `Info.plist` of the app, and there is silence until the user agrees.

## Changing the graph

`Section::edit` changes nodes and connections all at once. If anything is wrong, it returns the first error and changes nothing. Nodes that stay go on without a gap.

- Any number of nodes can be connected to `output()` and to a mixer, and one to most others. A node can go to several.
- Nodes of two sections cannot be connected; that is `NotInSection`. A bridge does it.
- What is connected or removed starts or ends at once. Fade it with a `Gain` where that would click.
- Removed nodes are dropped on a thread of the graph.

## Nodes

| Node | What it does |
|---|---|
| `source` | what a closure makes |
| `fifo` | what another thread writes, of any rate |
| `flow_audio` | an audio flow |
| `Mixer` | the sum of its inputs, with a gain and a matrix of channels for each |
| `Gain` | louder or quieter, at once or as a fade |
| `Equalizer` | up to 32 bands: peaks, shelves and passes |
| `Meter` | passes sound on and tells its peak and level |
| `bridge` | from one section to another |
| `fifo_sink` | for another thread to read |
| `flow_sink` | to an audio flow |

Changes by a control come about within 10 ms, so that they do not click.

A node of one's own implements `Node`. `process` runs on the thread of the device, so it must not wait, lock or allocate; `prepare` runs before that and may. What has to be done on another thread now and then goes into `upkeep`. `ProcessCx::time` is when the first frame of the block is heard, or in an input section, when it was recorded.

### Fifos

- `write` takes as much as there is room for, and `write_all` waits for room. Where nothing is there to play, the source is silent, and goes on with what comes next.
- Both ends take samples as `i16`, `i32` or `f32`, whichever slice they are called with. All of `i32` is full scale, so samples of 24 bits go into its upper ones. What is read as an integer is rounded, and stays at the limits beyond full scale.
- `prefill` has the source wait for some sound before it plays, for writers that are not steady.
- `live` is for a writer that gets its sound as it happens, by a clock of its own. The source keeps up with it by changing the speed.
- `fifo_sink` never waits for its reader. `FifoReader::lost` tells how much it left for too long.

## Bridges

The clocks of two devices never run at the same speed. A bridge reads at the speed that keeps the two together, and changes that by so little that it is not heard.

```rust
let main = graph.output(Device::Default)?;
let monitor = graph.output(Device::id(headphones))?;
let (send, receive) = bridge(2);
main.edit(|g| {
    let mix = g.add_mixer(&[camera, music]);
    g.connect(mix, g.output());
    g.add_after(mix, send);
})?;
monitor.edit(|g| {
    let from_main = g.add(receive);
    g.connect(from_main, g.output());
})?;
```

- The two ends can be in sections of one graph or of two.
- The sound comes as soon as it can, and later by the same amount all the time. `latency` is how irregular the devices may be without a gap, 3 ms unless told otherwise.
- With `delay`, each sound is heard that long after its time in the section it comes from. For two outputs to sound at the same moment, take both from bridges with the same delay; one of them may lead back to the section it comes from.
- What an input records goes to an output through a bridge too.

## Flows

```rust
let camera = flow_audio(&domain, camera_sound).delay(Duration::from_millis(100));
```

- With `delay`, each sample is heard that long after its own time, by the [clock](media-interposer.md#times-and-clocks) of the flow, whatever the device takes to play it. Video that [`flow_source`](ui.md#flows) shows with the same delay fits it.
- The delay has to be longer than samples take to come and the device takes to play them, which `Section::latency` tells. The flow's `history` has to cover it.
- `clock` gives a clock other than those of the system. It is not called on the thread of the device.
- Without a delay, samples play as soon as they can. The same goes for samples without times, which is logged.
- The flow may come and go. There is silence without a writer.
- `flow_sink` writes a flow at the rate of the section, in any format and with any channels. The time of each sample is when it is heard, or in an input section, when it was recorded.

## How it works

- A section is a plan: its nodes in an order that has each after its inputs, with a buffer for each. An edit makes a new plan on the calling thread. The thread of the device takes it at its next block, moves the nodes over, and gives the old one back to be dropped.
- One thread of the graph drops what comes back, calls `upkeep` about ten times a second, and opens devices again when they change.
- The thread of the device tries a lock only for settings that were changed, and goes on without them if another thread has it.
- To read sound of another clock or rate, a filter of 64 samples tells the signal between samples. The place it reads at is compared to where it should be, averaged over half a second, and the speed corrected by up to 1000 ppm. More than 10 ms away, it jumps there with a fade.

### macOS

- An output unit of the HAL plays and records. It converts the rate of what is played; an audio converter does that for what is recorded.
- Times are those the unit is called with, and the latency that the device and its stream tell.

### Windows

- WASAPI in shared mode, driven by events, on a thread of the class `Pro Audio`. The system converts the rate.
- Times come from the position of the stream. The nodes start once the device tells one, which takes some 20 ms.

## Check tool

```
cargo run --release -p lorius-audio --example audio-check -- devices
cargo run --release -p lorius-audio --example audio-check -- play \
    [--device <id>] [--second <id>] [--delay <ms>] [--volume <0-1>] [--rate <hz>] [--seconds <n>]
cargo run --release -p lorius-audio --example audio-check -- record \
    [--device <id>] [--rate <hz>] [--seconds <n>]
cargo run --release -p lorius-audio --features media-interposer --example audio-check -- flow \
    --flow <id> --domain <dir> [--delay <ms>] [--device <id>] [--volume <0-1>] [--seconds <n>]
```

- `play` plays a sine and prints once a second the state and latency of the device, how far its clock is from that of the system, how irregular its times are, and breaks in the sine. With `--second` a bridge takes the sine to another device.
- `record` prints how loud the first channel of an input is.
- `flow` plays the audio flow of [`flow-check write`](media-interposer.md#check-tool), and prints how far samples are heard from the time they are due. That sound is too quiet to hear.
