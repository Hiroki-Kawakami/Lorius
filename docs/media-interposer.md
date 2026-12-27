# lorius-media-interposer

Passes uncompressed media between processes on one machine with low latency. A writer publishes grains into a flow, and readers in other processes use them in place, in host memory or on the GPU. The model and API resemble MXL (domain, flow, grain, index) without being compatible with it. macOS and Windows are implemented; elsewhere the crate is empty.

It stands on its own, without a window. `lorius-ui` shows its flows with [`flow_source`](ui.md#flows).

## Concepts

| Term | Meaning |
|---|---|
| domain | A directory. Processes that open the same domain share its flows |
| flow | A ring of grains with one writer and up to 64 readers, identified by a UUID |
| grain | One unit of a flow: a video frame, or a block of bytes |
| index | The number the writer gives a grain |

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
  "index": "sequential",
  "grain_rate": { "numerator": 60000, "denominator": 1001 }
}
```

| Field | Meaning |
|---|---|
| `id` | Lowercase hyphenated UUID |
| `kind` | `video`, as [below](#video), or `data` with `grain_size` in bytes |
| `storage` | `host` (shared memory) or `gpu` (surfaces). `gpu` needs a `video` flow |
| `max_hold` | How many grains a reader may hold; see [Holding grains](#holding-grains). Required, at least 1 |
| `index` | What indexes mean. Optional; only `sequential` exists |
| `grain_rate` | Grains a second. Optional; it only informs readers |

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

## Grains and indexes

- The writer chooses each grain's index in `open_grain(index)`. Indexes must increase and may skip.
- With `sequential`, indexes carry no time. `current_index()` is the latest committed index.
- Readers read the latest grain or a grain by index. A grain that was skipped or already overwritten is `GrainUnavailable`; one not committed yet is waited for, or `GrainNotReady` without waiting.
- Each slot has fields for a timestamp and the clock it is on, which commit sets to 0. They are not exposed yet.

## Holding grains

The library covers low-latency handoff only. A reader that wants to keep a grain longer copies it.

- A reader must drop grain `i` before the writer commits grain `i + max_hold`.
- The writer never waits for readers. A reader that holds a grain longer is detached: the writer stops respecting it, and the reader's later calls fail with `Detached`. Other readers are not affected. A detached reader opens the flow again to continue.
- The ring has `max_hold + 1` slots, independent of the number of readers.
- Contents of a grain held by a detached reader are unspecified.

## Shared memory

```
header     signature "MIGRAIN1", slot and reader counts, sizes and offsets,
           closed, notify, latest committed index + 1, GPU (0 where surfaces are of none)
slots      state (empty / writing / committed), index, timestamp, clock,
           surface ID (0 where surfaces are found by name)
readers    state (free / active / detached), cursor
payloads   one per slot, host flows only
```

- The signature identifies the whole structure. An incompatible change gets a new signature; a newer version reads an older structure by keeping its implementation.
- The writer stores the reader count in the header and readers take offsets from it, so the 64-reader limit can change without breaking existing writers.
- Each reader publishes its cursor: the oldest index it holds.
- To write, the writer takes an empty slot, or else the slot with the oldest grain older than every active reader's cursor. If there is none, it detaches the readers at the smallest cursor and looks again.
- Writer and reader use sequentially consistent operations in opposite orders. A reader publishes its cursor and then checks the slot again; the writer marks the slot writing and then reads the cursors again. One of them always sees the other.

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
    [--storage host|gpu] [--max-hold <grains>] [--seconds <n>]
cargo run --release -p lorius-media-interposer --example flow-check -- read \
    [--domain <dir>] --flow <id> [--as bytes|surface] [--stamps on|off] [--seconds <n>]
```

- `write` collects garbage in the domain, creates a video flow and prints its ID. It writes grains at the rate, by default 1920x1080 at 60 fps on the GPU, stamping each with its index and the time just before commit. Only the stamp is written; the rest of the image is left as it is.
- `read` reads every grain and prints, once a second, the grains read, missed and whose stamp did not match the index, how often the reader was detached, and the time from commit to read. With `--stamps off`, for writers that do not stamp grains, it prints the first pixel of the last grain instead of the stamp figures.
- The domain defaults to `media-interposer-check` in the temporary directory.
