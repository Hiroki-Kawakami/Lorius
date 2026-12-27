# lorius-media-interposer

Passes uncompressed media between processes on one machine with low latency. A writer publishes grains into a flow, and readers in other processes use them in place, in host memory or on the GPU. Sound goes by samples, which readers copy. The model and API resemble MXL (domain, flow, grain, index) without being compatible with it. macOS and Windows are implemented; elsewhere the crate is empty.

It stands on its own, without a window. `lorius-ui` shows its flows with [`flow_source`](ui.md#flows), and `lorius-audio` plays and writes those of sound with [`flow_audio` and `flow_sink`](audio.md#flows).

## Concepts

| Term | Meaning |
|---|---|
| domain | A directory. Processes that open the same domain share its flows |
| flow | A ring of grains or samples with one writer and up to 64 readers, identified by a UUID |
| grain | One unit of a flow: a video frame, or a block of bytes |
| sample | One value of each channel of an audio flow |
| index | The number the writer gives a grain or a sample |
| clock | What the times of grains and samples are of |

## Domain

```
<domain>/
  <id>.lock                    writer lock: held exclusively by the flow's writer
  <id>/
    flow.json                  the flow definition
    shm                        name of the current writer's shared memory
    <shm>.readers/<n>.lock     held by the reader using reader entry n
```

- The writer lock lies outside the flow directory, so garbage collection can remove the directory while a writer is opening the lock.
- A flow is active while its writer lock is held. `Instance::is_flow_active` checks it with a shared lock.
- `Instance::garbage_collect_flows` removes every inactive flow: its directory, its lock file and its shared memory. Other entries in the domain are left alone.

## Flow definition

```json
{
  "id": "01234567-89ab-4def-8123-456789abcdef",
  "kind": {
    "type": "video",
    "width": 1920,
    "height": 1080,
    "pixel_format": "nv12",
    "alpha": "opaque",
    "color": { "primaries": "bt709", "transfer": "bt709" },
    "yuv": { "matrix": "bt709", "range": "limited", "siting": "left" }
  },
  "storage": "gpu",
  "max_hold": 3,
  "history": 6,
  "index": "sequential",
  "clock": "host",
  "grain_rate": { "numerator": 60000, "denominator": 1001 }
}
```

| Field | Meaning |
|---|---|
| `id` | Lowercase hyphenated UUID |
| `kind` | `video`, as [below](#video), `audio`, as [there](#audio), or `data` with `grain_size` in bytes |
| `storage` | `host` (shared memory) or `gpu` (surfaces). `gpu` needs a `video` flow |
| `max_hold` | How many grains a reader may hold; see [Holding grains](#holding-grains). At least 1; not for audio |
| `history` | How many grains before the latest can still be read. Optional, 0 by default; audio has its own |
| `index` | What indexes mean. Optional; only `sequential` exists |
| `clock` | `host`, `tai` or a name of your own; see [Times and clocks](#times-and-clocks). Optional; without it, nothing in the flow has a time |
| `grain_rate` | Grains a second. Optional, and not for audio; it tells readers how long a grain shows |

- The definition is how processes of the library describe a flow to each other; applications pass it as a `FlowDefinition`.
- Unknown fields are rejected.

### Video

| Field | Meaning |
|---|---|
| `width`, `height` | In pixels, 1 to 65535 |
| `pixel_format` | One of those below |
| `alpha` | `opaque`, `straight` or `premultiplied`. Formats without alpha are `opaque` |
| `color` | `primaries`: `bt709` (those of sRGB too), `bt2020` or `display_p3`. `transfer`: `srgb`, `bt709`, `pq` or `hlg` |
| `yuv` | `matrix`: `bt601`, `bt709` or `bt2020`. `range`: `limited` or `full`. `siting`: `center`, `left` or `top_left`. Required for formats with chroma, and only for them |

| Format | Planes in host memory |
|---|---|
| `rgba8`, `bgra8` | 4 bytes a pixel, in the order of the name |
| `nv12` | luma of 8 bits, then Cb and Cr in turn, half as wide and high |
| `p010` | as `nv12`, with 10 bits at the top of 16 |
| `p210` | as `p010`, with chroma half as wide and as high as luma |

- Planes follow each other, and rows are tightly packed. Chroma is rounded up where a side is odd. `VideoFormat::planes` tells where each is.
- The library only passes on what colors mean. It converts nothing.

### Audio

```json
"kind": {
  "type": "audio",
  "sample_rate": 48000,
  "channels": 2,
  "layout": ["left", "right"],
  "format": "float32",
  "history": 48000,
  "max_write": 4800
}
```

| Field | Meaning |
|---|---|
| `sample_rate` | Samples a second |
| `channels` | At least 1 |
| `layout` | What each channel is for: `mono`, `left`, `right`, `center`, `low_frequency`, `side_left`, `side_right`, `back_left`, `back_right` or `other`. Optional |
| `format` | `s16`, `s24` (the upper 24 bits of 32), `s32` or `float32` |
| `history` | How many of the latest samples can be read at least |
| `max_write` | How many samples can be written at once |

## Grains and indexes

- The writer chooses each grain's index in `open_grain(index)`. Indexes must increase and may skip.
- With `sequential`, indexes carry no time. `current_index()` is the latest committed index.
- Readers read the latest grain or a grain by index. A grain that was skipped or already overwritten is `GrainUnavailable`; one not committed yet is waited for, or `GrainNotReady` without waiting.

## Samples

`Instance::create_audio_writer` and `create_audio_reader` are for audio flows, as `create_flow_writer` and `create_flow_reader` are for others.

- An index counts samples of one channel. `AudioWriter::write(index, time, samples)` writes from `index` on, which must not be before the end of what was written. What it skips cannot be read.
- `AudioReader::read(index, samples, timeout)` copies from any index in `available()`, as many samples as asked for, however they were written. It waits for what is to come. If some were skipped or already overwritten, it fails with `SamplesUnavailable`.
- Both take samples `Interleaved`, one of each channel in turn, or `Planar`, a slice for each channel.
- Samples are written as the type of the format: `i16`, `i32` for `s24` and `s32`, or `f32`. They are read as that type, or from any format as `f32` with -1 to 1 for full scale.
- `write` and the calls with `non_blocking` in their name take no locks and allocate nothing, so audio callbacks can use them. `write` calls into the system only while a reader waits.
- The writer never waits for readers, and no reader is detached.
- The library does not resample or play sound. [lorius-audio](audio.md#flows) does.

## Times and clocks

A time is when what a grain or a sample holds was captured or made, in nanoseconds of the flow's clock.

- `GrainWriteAccess::set_time` gives a grain its time, and `Grain::time` tells it. What passes grains on keeps their time.
- Every write of samples gives the time of the first one, if the flow has a clock. `AudioReader::time_of` and `index_at` tell the time of any sample and the sample at any time. They count by the sample rate from a time given at most `max_write` + 64 samples before.

| Clock | Time |
|---|---|
| `host` | That of the system since it started: `mach_absolute_time` or `QueryPerformanceCounter`, in nanoseconds. Times that the system gives for video and sound are of this one |
| `tai` | International atomic time since 1970. From the system's clock, so only as exact as that is set |
| any other name | One that applications know by that name, such as that of a network or a studio |

- `Instance::with_clock(name, clock)` gives an instance what tells the time of a named clock, or a better one for `tai`. It implements `Clock`: `now` tells the time, and `now_with_host` that along with the time of `host` at the same moment, for calculating between the two. By default the latter is an estimate made from `now`; a clock that knows both exactly should tell them itself.
- Where a clock gets its time is up to it. A jump of the clock is for it to notice as well, and to fail with `Error::Clock` where it cannot tell the time.
- A reader's `clock()` is the clock of its flow, or `NoClock` if the instance was not given it. Flows can be read by time without it.
- The library never converts between clocks. To use flows of different clocks together, the application has to relate them.

### Reading by time

- `FlowReader::get_grain_at(time, timeout)` returns the grain to show at `time`: the last one whose time is not after it. It waits until no other can be the one, which is when the next grain is there or, with a `grain_rate`, while the grain still shows. The non-blocking one returns the best there is.
- `AudioReader::read_at(time, samples, timeout)` reads from the sample at `time` on and returns its index.
- What is older than the ring holds is `TimeUnavailable`, so `history` has to be long enough for how far back readers look.
- `wait_for_times` waits for several flows of the same clock, each with a time to reach. A flow of grains is there once the grain to show at that time is known, and an audio flow once all samples before that time are. Flows of different clocks fail with `ClocksDiffer`.

## Holding grains

The library covers low-latency handoff only. A reader that wants to keep a grain longer copies it.

- A reader must drop grain `i` before the writer commits grain `i + max_hold`.
- The writer never waits for readers. A reader that holds a grain longer is detached: the writer stops respecting it, and the reader's later calls fail with `Detached`. Other readers are not affected. A detached reader opens the flow again to continue.
- The ring has `max_hold + history + 1` slots, independent of the number of readers. With a `history`, a grain may be held for that many commits more.
- Contents of a grain held by a detached reader are unspecified.

## Shared memory

```
header     signature "MIGRAIN1", slot and reader counts, sizes and offsets,
           closed, notify, latest committed index + 1, GPU (0 where surfaces are of none)
slots      state (empty / writing / committed), whether it has a time, index, time,
           surface ID (0 where surfaces are found by name)
readers    state (free / active / detached), cursor
payloads   one per slot, host flows only
```

- The signature identifies the whole structure. An incompatible change gets a new signature; a newer version reads an older structure by keeping its implementation.
- The writer stores the reader count in the header and readers take offsets from it, so the 64-reader limit can change without breaking existing writers.
- Each reader publishes its cursor: the oldest index it holds.
- To write, the writer takes an empty slot, or else the slot with the oldest grain older than every active reader's cursor. If there is none, it detaches the readers at the smallest cursor and looks again.
- Writer and reader use sequentially consistent operations in opposite orders. A reader publishes its cursor and then checks the slot again; the writer marks the slot writing and then reads the cursors again. One of them always sees the other.

An audio flow has the same parts with other contents, and the signature "MIAUDIO1":

```
header     as above, with latest being the last sample written + 1, and besides:
           writing (one past the last sample being written), marks begun, marks complete,
           waiting (threads that wait)
marks      in place of slots: index, start of what was skipped before it, time
readers    as above, without cursors
payloads   one ring of history + max_write samples per channel
```

- The writer announces the end of what it writes in `writing`, writes the samples, and then moves `latest`. A reader copies and then looks at `writing`: if that has come so far that what it copied may have been overwritten, it returns nothing.
- A mark tells the time of one sample. The writer makes one where samples were skipped, and otherwise with the first write at least 64 samples after the last mark. So there are always marks for all samples in the ring, however short writes are.

## Writers

- `Instance::create_flow_writer` takes the writer lock, waiting up to 100 ms for processes that hold it briefly, and fails with `WriterExists` if another writer owns the flow. It writes `flow.json` and reports whether the definition was new or changed.
- Every writer starts a new shared memory object named `/mi-<16 hex digits>` with an empty ring. If an earlier writer ended without closing its ring, the new writer closes it, so that the earlier writer's readers stop waiting, and removes its name.
- One grain is open at a time. `commit` publishes it and wakes waiting readers. Dropping it uncommitted discards it.
- Contents written by a GPU must be complete before `commit`; a writer commits from the GPU work's completion.
- Dropping the writer closes the ring. Readers keep the grains they hold, but get `FlowInactive` from then on.

## Readers

- `Instance::create_flow_reader` takes a free reader entry by locking its file, and fails with `ReadersFull` if there is none, or `FlowInactive` without a writer.
- A reader whose process died is not looked for: its cursor gets it detached like a slow reader, and the next reader takes its entry over through the lock.
- Grains can be sent to other threads, for example to be dropped from the completion of GPU work that reads them.
- A waiting reader returns `FlowInactive` when the ring is closed or the writer lock is free. A writer that crashed wakes nobody, so waits are cut into 100 ms pieces to check the lock.
- `is_active` tells, without waiting, whether the reader's ring can still get grains: false once it is closed or the writer lock is free. A new writer of the flow starts another ring, which needs a new reader.

## Surfaces and GPU flows

- `Surface` is an image the GPU can use in place, with its `VideoFormat`. The platform object is reached through the extension traits in `os`, as told for each system below.
- A writer writes a host flow through `payload_mut()` and a GPU flow through `surface()`. Calling the other one panics.
- A reader can read any video grain both ways; the library transfers when the form differs from the storage:
  - `payload()` of a GPU grain maps the surface, or copies it when its rows are padded or its planes lie apart.
  - `surface()` of a host grain copies it into a surface the reader keeps per slot. Its contents are valid while the grain is held.
  - `surface()` of a data flow fails with `Unsupported`.

### macOS

- Host flows use POSIX shared memory (`shm_open`), which stays in RAM.
- `os::macos::SurfaceExt::io_surface()` gives the IOSurface. No GPU API is used, and surfaces work on every GPU.
- A GPU flow's writer creates one IOSurface per slot when it starts, with `kIOSurfaceIsGlobal`, and stores the IDs in the slots. Readers find them with `IOSurfaceLookup` when they open the flow. Global surfaces are deprecated and any process can look them up, but passing mach ports instead needs a launchd service or XPC.
- Readers wait with `os_sync_wait_on_address` shared between processes. Only Apple Silicon is supported.
- Locks are `flock` locks through the standard library.

### Windows

- Shared memory is a file mapping backed by the page file, named `Local\mi-<16 hex digits>`, so flows are shared within one login session. It lasts as long as a process has it open.
- Surfaces are Direct3D 11 textures. `os::windows::InstanceExt::with_device` has an instance use the application's device; without it, the instance makes one when it first needs it. That can take longer than a reader may hold a grain, so readers that call `surface()` on grains of host flows should pass a device.
- `os::windows::SurfaceExt::textures()` gives the textures, and `shared_handles()` NT handles to open them with other devices on the same GPU, those of Direct3D 12 among them.

| Format | Textures |
|---|---|
| `rgba8`, `bgra8` | one |
| `nv12`, `p010` | one, `DXGI_FORMAT_NV12` or `DXGI_FORMAT_P010` |
| `p210` | luma in `R16_UNORM` and chroma in `R16G16_UNORM`, as DXGI has no such format |

- Direct3D has no `nv12` or `p010` textures with an odd side. A GPU flow of that kind is refused with `Unsupported`. A host flow works, and its surfaces have luma and chroma in two textures, as with `p210`.
- A GPU flow's writer creates the textures of every slot when it starts, shared by NT handles with names made from that of the shared memory. There is no keyed mutex: a writer waits until its GPU work is done before `commit`.
- Textures cannot be shared between GPUs. A reader on another GPU than the writer reads grains with a device on the writer's GPU, and `surface()` copies them through host memory. This is logged once for each flow.
- Where the library copies into a surface with a device it was given, the copy is queued on the immediate context. Work of the same device after it sees the grain; other devices must wait for it.
- Each reader entry has a named event, which the writer sets for the readers in use.
- Locks are `LockFileEx` locks through the standard library.

## Check tool

```
cargo run --release -p lorius-media-interposer --example flow-check -- write \
    [--domain <dir>] [--flow <id>] [--size <w>x<h>] [--rate <fps>] \
    [--storage host|gpu] [--max-hold <grains>] [--audio-flow <id>] [--seconds <n>]
cargo run --release -p lorius-media-interposer --example flow-check -- read \
    [--domain <dir>] --flow <id> [--as bytes|surface] [--stamps on|off] \
    [--audio-flow <id>] [--seconds <n>]
```

- `write` collects garbage in the domain, creates a video flow and prints its ID. It writes grains at the rate, by default 1920x1080 at 60 fps on the GPU, stamping each with its index and the time just before commit. Only the stamp is written; the rest of the image is left as it is.
- `read` reads every grain and prints, once a second, the grains read, missed and whose stamp did not match the index, how often the reader was detached, and the time from commit to read. With `--stamps off`, for writers that do not stamp grains, it prints the first pixel of the last grain instead of the stamp figures.
- With `--audio-flow`, `write` writes an audio flow along with the video, whose samples tell their index. `read` then reads the sound at the time of each grain, checks it, and prints how many samples it was off at most.
- The domain defaults to `media-interposer-check` in the temporary directory.
