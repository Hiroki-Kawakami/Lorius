# lorius-gfx

2D drawing on the GPU, with the same result on every platform. It draws boxes, lines and curves, shadows, images and masks given a color. It knows nothing of windows, layout or text: glyphs come to it as masks, and what a control looks like is up to its user. It uses Metal on macOS and Direct3D 11 on Windows.

## Drawing

```rust
let device = Device::new()?;
let renderer = Renderer::new(&device)?;
let target = device.texture(640, 480, TextureFormat::Target)?;

let mut canvas = Canvas::new(2.0);
canvas.shape(
    Rect::new(16.0, 16.0, 72.0, 24.0),
    &Shape {
        radius: Corners::all(5.0),
        fill: Color::rgb(0x3d6daa).into(),
        border: Some(Border {
            width: 0.5,
            fill: Color::rgb(0xffffff).alpha(0.3).into(),
        }),
    },
);

let mut commands = device.commands()?;
renderer.draw(&mut commands, &target, Some(Color::rgb(0x1b1d1f)), &canvas)?;
commands.commit_and_wait()?;
```

- A `Canvas` lists what to draw, back to front, and touches no GPU until `Renderer::draw`. Several canvases can be drawn in one `Commands`.
- `Commands::commit_and_wait` blocks until the GPU is done. `commit_then` returns at once and calls a function when it is, on another thread. `commit` returns at once and tells nothing more, not even of a failure.
- `os::macos::DeviceExt::texture_from_io_surface` makes a texture of an IOSurface without a copy, to draw into or as an image. `texture_from_io_surface_plane` does so for a plane of one that has luma and chroma apart.
- `os::windows::DeviceExt::texture_from_d3d11` does the same for a texture of the device's own, and `texture_from_shared_handle` for one that another device on the same GPU shares by an NT handle. What the other device draws must have finished before, as nothing makes one wait for the other. Textures with a keyed mutex are refused. `texture_from_d3d11_plane` makes a texture of the luma or the chroma of one in NV12 or P010, to draw as an image.

### Coordinates

Rects are in points, y downward, and `Canvas::new` takes the physical pixels per point. Edges of boxes, images and clips move to the nearest pixel, so they are sharp at any scale. Radii, blurs, shadow offsets and paths are not rounded.

### Colors

Colors are sRGB-encoded and blend as encoded, as in browsers and design tools. Targets hold premultiplied colors, so an image that was drawn by a `Renderer` needs `Alpha::Premultiplied`.

`Color::oklch` makes a color of lightness, chroma and hue, and `mix` mixes two in OKLab, both as in CSS. `over` gives the one color that two drawn over each other show.

### Boxes

- The border lies inside the edge and over the fill: a translucent border shows the fill under it.
- Fills and borders are a color or a `LinearGradient` of up to 4 colors, whose angle is in degrees clockwise from upward, as in CSS. `LinearGradient::length` turns a distance in points into a stop. `ends_within` limits what is at the ends of a gradient of 4 colors to a number of points, whatever the size of the box. `Fill::mix` is a fill between two others.
- Radii that do not fit are scaled down together, as in CSS.

### Thin lines

A border, or a side of a box, thinner than a pixel is drawn a whole pixel wide, so it looks the same on all sides wherever it lies, and its alpha is multiplied by `width ^ n`, with the width in pixels. `n` goes from 1 for black to 0.7 for white by the color's lightness. In proportion (`n = 1`), light lines would come out too faint, because encoded colors do not add up as light does. For half a pixel, black gets 0.5 and white 0.62.

A line of a path is drawn so too, wherever it lies between pixels.

### Lines and curves

```rust
let line = Path::smooth(points);
let below = line.clone().line_to(right).line_to(left).close();
canvas.fill(&below.gradient_box(chart), shade);
canvas.stroke(&line, &Stroke::width(2.0).cap(Cap::Round), blue);
```

A `Path` is made of `Path::from` a point with `line_to`, `quad_to`, `curve_to`, `arc_to` and `close`, or of these:

| Function | Path |
|---|---|
| `Path::lines` | straight from each point to the next |
| `Path::smooth` | a curve through points that go from left to right, as in a graph. It does not go above or below the two points it is between |
| `Path::arc` | part of a circle, between two angles in degrees clockwise from upward |

- `move_to` begins another line in the same path, and `with` adds those of another path.
- `fill` colors what the lines go around. A line within another makes a hole if it goes the other way around, or whichever way with `even_odd`.
- `stroke` colors the lines, as wide as its `Stroke` tells, with its `cap` at the ends, `join` at the corners, and `dashes`. A line that crosses itself does not show through there.
- Gradients run over the box around the path, without the width of the line. With `gradient_box` they run over a box of one's own, so colors stay where they are as the path changes.
- Paths are not moved to whole pixels: a curve would come out uneven, and move in steps. A box is the sharper choice for a line straight across or down.
- `contains` tells whether filling a path covers a point, and `distance` how far a point is from its lines, to find what the pointer is on.
- Where two edges of the same path share a pixel, as in the tip of a sharp corner of a thin line, it can come out up to that much stronger.

The GPU finds how much of each pixel a path covers, from the edges in the same square of 16 pixels. What is outside the clips takes no time there. Many thousands of points close together take more: of a long recording, draw the highest and the lowest of what falls on each pixel.

### Shadows

- `shadow` is drawn under the box as well, so it shows through a box that is not opaque.
- `inner_shadow` falls from the edge into the box.
- `blur` means what it does in CSS: a Gaussian with a deviation of half of it. With a blur of 0 the shadow has a sharp edge.

### Clips

`Canvas::clip` takes a function and clips what it draws. Clips nest to any depth, and each can have rounded corners.

### Layers

`Canvas::layer` takes a function too, and draws what it draws as one picture: faded, scaled and turned as a whole, by a `LayerStyle`. Parts that overlap do not show through each other as the layer fades. What is drawn before the layer is scaled is at the pixels it would have without it, so a layer that is scaled or turned is filtered. Each layer takes a texture as large as what shows of it while it is drawn, so only what needs one is to be in one.

A `Layer` made of a canvas is such a picture to keep. `Canvas::put_layer` draws it, moved by whole pixels and changed by a style. The texture stays as long as the `Layer` does and is drawn into only when more of the picture shows than before, so a motion does not draw what moves again. Out of sight, it is let go.

`Canvas::place_layer` draws a `Layer` whose canvas has a scale of its own, where a `LayerPlace` says: scaled in each direction, mirrored where that is negative, and turned. With a canvas as many times finer as it is scaled, what is in it stays sharp. Turned by quarters, its pixels are then copied one to one.

### Drawing only what changed

`Renderer::draw_in` draws only in an `Area`, a few boxes, of a target that holds what is right for the rest. It gives the same pixels there as drawing all, over the same color. Commands that do not reach the area are not sent to the GPU. If the boxes take more than half of the target, it draws all, which then costs less.

A `Canvas` can be kept to compare and to draw from again. `Canvas::position` tells how much is on it, so two of these are a part of it:

- `add_changes` adds to an `Area` where a part looks other than one of another canvas, and `add_reach` all that a part reaches. What a texture holds is not compared.
- `append` draws a part of another canvas again. The clips around both must be the same, which `is_same_clip` tells.
- `clear_within` begins a part for a place inside the clips of another canvas, and `replace` puts it there, if it takes as many commands of each kind as what is there.

### Images

`Canvas::image` stretches a part of a texture over a box. `Alpha` tells how the colors of the texture relate to its alpha.

A texture drawn at less than half its size skips pixels, and flickers as it moves. `Device::texture_with_levels` makes one with smaller copies of the picture, each half as large as the one before, which `write_level` fills. The canvas takes from the two nearest to the size drawn at.

`Canvas::yuv` draws a picture whose luma and chroma are in textures of their own, as videos and cameras have them. Chroma can have half the width and height, rounded up. A `Yuv` tells the matrix, the range and where chroma lies. Channels can have 8 bits, or up to 16 with the value at the top. The colors come out in sRGB as they are, so those of BT.2020 are not brought into its smaller gamut.

`Canvas::shows` tells whether a box is outside the clips, to save making a texture for it.

### Masks

`Canvas::mask` colors the first channel of a texture, such as an atlas of glyphs. At the size of its source, pixels are copied as they are. At any other size they are filtered, and neighbors in the atlas can bleed in unless there is a gap between them.

## Shaders of one's own

`gpu` is the layer the canvas is built on. `Device::pipeline` takes a `ShaderSource` with the source for each graphics API, and `Commands::render_pass` a target to draw into. What a pipeline of `Device::replacing_pipeline` draws takes the place of what is there instead of blending with it. `RenderPass::set_scissor` limits what shows to a box. What is bound has the same number in every API:

| | Number |
|---|---|
| Constants, up to 4 KiB | 0 |
| Buffers | 1 to 7 |
| Textures | 8 to 15 |
| Sampler, linear | 0 |
| Sampler, nearest | 1 |

In Slang these are `b0`, `t1` to `t7`, `t8` to `t15`, `s0` and `s1`. Buffers cannot start at `t0`: Metal numbers them together with the constants.

## Changing the shaders

The sources are in `crates/lorius-gfx/shaders`, and what is built is the generated code in `src/generated`, so building the crate does not need Slang. After a change, run this in the development shell:

```
tools/generate-shaders.sh
```

It generates Metal code and HLSL (shader model 5.0), and makes sure that the sources translate to SPIR-V and WGSL, without keeping those. `--check` only tells whether the generated code is up to date.

## Checking

```
cargo test -p lorius-gfx
```

The tests need a GPU, but no window or permission. They compare drawings at scales of 1, 1.5 and 2 with the images in `tests/golden`, allowing each channel to be 2 off. A drawing that differs is saved to the path in the failure message. If the change is intended, look at the drawing, then replace the images with `LORIUS_UPDATE_GOLDEN=1`.

`cargo run -p lorius-gfx --example reference -- <directory>` draws a few controls in dark and light at each scale. `1x-linear.png` has thin lines fading in proportion, to compare with `1x.png`.
