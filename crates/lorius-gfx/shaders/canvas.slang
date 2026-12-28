// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Hiroki Kawakami

// Positions are in pixels of the target, y downward. Colors are premultiplied. Corner radii go
// clockwise from the top left. The structures match those in src/canvas/instance.rs.

static const uint NONE = 0xffffffff;

static const uint SHAPE = 0;
static const uint DROP_SHADOW = 1;
static const uint INNER_SHADOW = 2;

static const uint MASK = 0;
static const uint STRAIGHT = 1;
static const uint PREMULTIPLIED = 2;
static const uint OPAQUE = 3;

// What a sprite of YUV has for its kind, joined.
static const uint BT601 = 0;
static const uint BT709 = 1;
static const uint MATRIX_BITS = 3;
static const uint FULL_RANGE = 4;
static const uint WIDE = 8;
static const uint CR_FIRST = 16;
static const uint CR_APART = 32;
static const uint LEFT = 64;
static const uint TOP = 128;

struct Target
{
    float2 size;
    // SV_InstanceID counts from 0 in some APIs and from the draw's first instance in others.
    uint first;
    uint padding;
};

struct Clip
{
    float4 rect;
    float4 radii;
    uint parent;
    uint3 padding;
};

struct Shape
{
    // What is drawn; for a drop shadow, wider than what casts it.
    float4 rect;
    float4 radii;
    float4 fill;
    float4 border;
    // The rect that casts a shadow.
    float4 caster;
    float border_width;
    float sigma;
    float2 padding;
    uint fill_gradient;
    uint border_gradient;
    uint clip;
    uint kind;
};

struct Gradient
{
    float4 colors[4];
    float4 stops;
    // Where the gradient starts, from the top left of the shape, and its direction over its length.
    float2 start;
    float2 along;
};

struct Sprite
{
    float4 rect;
    float4 uv;
    float4 color;
    float4 radii;
    uint clip;
    uint kind;
    // Of the texture, between two for one in between; below 0 to not filter at all.
    float level;
    // Clockwise around the middle of the rect, in radians.
    float turn;
};

// A part of a path that is filled.
struct Tile
{
    float4 rect;
    float4 fill;
    // The top left, from that of the box gradients run over.
    float2 from;
    uint fill_gradient;
    uint clip;
    uint first_edge;
    uint edge_count;
    // How often the path goes around the top left.
    int winding;
    uint is_even_odd;
};

[[vk::binding(0)]] ConstantBuffer<Target> target : register(b0);
[[vk::binding(1)]] StructuredBuffer<Clip> clips : register(t1);
[[vk::binding(2)]] StructuredBuffer<Shape> shapes : register(t2);
[[vk::binding(3)]] StructuredBuffer<Gradient> gradients : register(t3);
[[vk::binding(4)]] StructuredBuffer<Sprite> sprites : register(t4);
[[vk::binding(5)]] StructuredBuffer<Tile> tiles : register(t5);
// From one point to another, from the top left of the tile.
[[vk::binding(6)]] StructuredBuffer<float4> edges : register(t6);
[[vk::binding(8)]] Texture2D<float4> image : register(t8);
[[vk::binding(9)]] Texture2D<float4> chroma : register(t9);
[[vk::binding(10)]] Texture2D<float4> chroma_apart : register(t10);
[[vk::binding(16)]] SamplerState linear_sampler : register(s0);
[[vk::binding(17)]] SamplerState nearest_sampler : register(s1);

float4 on_target(float2 pixel)
{
    return float4(pixel / target.size * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
}

// Distance from p to a box of half_size centered on the origin.
float rounded_box(float2 p, float2 half_size, float4 radii)
{
    float2 side = p.x < 0.0 ? radii.xw : radii.yz;
    float r = p.y < 0.0 ? side.x : side.y;
    float2 q = abs(p) - half_size + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

float coverage(float2 p, float2 half_size, float4 radii)
{
    return saturate(0.5 - rounded_box(p, half_size, radii));
}

float clip_coverage(float2 pixel, uint index)
{
    float covered = 1.0;
    while (index != NONE)
    {
        Clip clip = clips[index];
        float2 half_size = clip.rect.zw * 0.5;
        covered *= coverage(pixel - clip.rect.xy - half_size, half_size, clip.radii);
        index = clip.parent;
    }
    return covered;
}

float4 gradient_color(uint index, float2 local)
{
    Gradient g = gradients[index];
    float t = dot(local - g.start, g.along);
    float4 color = g.colors[0];
    for (int i = 0; i < 3; i++)
    {
        float span = max(g.stops[i + 1] - g.stops[i], 1e-6);
        color = lerp(color, g.colors[i + 1], saturate((t - g.stops[i]) / span));
    }
    return color;
}

// The integral of a Gaussian from far left up to x.
float gaussian_up_to(float x, float sigma)
{
    float t = x / (sigma * 1.41421356);
    float s = t < 0.0 ? -1.0 : 1.0;
    float a = abs(t);
    float d = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    d *= d;
    return 0.5 + 0.5 * (s - s / (d * d));
}

// How far the edge of a corner of radius r is drawn in at the height y from the box's middle.
float corner_inset(float y, float half_height, float r)
{
    float into = max(abs(y) - half_height + r, 0.0);
    return r - sqrt(max(r * r - into * into, 0.0));
}

// The box blurred by a Gaussian: exact across, summed over a few rows down.
float blurred_box(float2 p, float2 half_size, float4 radii, float sigma)
{
    static const int ROWS = 12;
    float low = clamp(-3.0 * sigma, p.y - half_size.y, p.y + half_size.y);
    float high = clamp(3.0 * sigma, p.y - half_size.y, p.y + half_size.y);
    float height = (high - low) / ROWS;
    float total = 0.0;
    for (int i = 0; i < ROWS; i++)
    {
        float offset = low + (float(i) + 0.5) * height;
        float y = p.y - offset;
        float2 r = y < 0.0 ? radii.xy : radii.wz;
        float left = -half_size.x + corner_inset(y, half_size.y, r.x);
        float right = half_size.x - corner_inset(y, half_size.y, r.y);
        float row = gaussian_up_to(p.x - left, sigma) - gaussian_up_to(p.x - right, sigma);
        total += row * exp(-offset * offset / (2.0 * sigma * sigma)) * height;
    }
    return total / (sigma * 2.50662827);
}

struct ShapeVertex
{
    float4 position : SV_Position;
    float2 local : LOCAL;
    nointerpolation uint index : INDEX;
};

[shader("vertex")]
ShapeVertex shape_vertex(uint vertex : SV_VertexID, uint instance : SV_InstanceID)
{
    uint index = target.first + instance;
    float4 rect = shapes[index].rect;
    float2 local = float2(vertex & 1, vertex >> 1) * rect.zw;
    ShapeVertex result;
    result.position = on_target(rect.xy + local);
    result.local = local;
    result.index = index;
    return result;
}

[shader("fragment")]
float4 shape_fragment(ShapeVertex v) : SV_Target
{
    Shape s = shapes[v.index];
    float clipped = clip_coverage(v.position.xy, s.clip);
    float2 half_size = s.rect.zw * 0.5;
    float2 p = v.local - half_size;

    if (s.kind != SHAPE)
    {
        float2 caster_half = s.caster.zw * 0.5;
        float2 from_caster = s.rect.xy + v.local - s.caster.xy - caster_half;
        float shade = s.sigma > 0.0
            ? blurred_box(from_caster, caster_half, s.radii, s.sigma)
            : coverage(from_caster, caster_half, s.radii);
        if (s.kind == INNER_SHADOW)
        {
            shade = (1.0 - shade) * coverage(p, half_size, s.radii);
        }
        return s.fill * shade * clipped;
    }

    float4 color = s.fill;
    if (s.fill_gradient != NONE)
    {
        color = gradient_color(s.fill_gradient, v.local);
    }
    if (s.border_width > 0.0)
    {
        float4 border = s.border;
        if (s.border_gradient != NONE)
        {
            border = gradient_color(s.border_gradient, v.local);
        }
        float2 inner_half = half_size - s.border_width;
        float inside = 0.0;
        if (min(inner_half.x, inner_half.y) > 0.0)
        {
            inside = coverage(p, inner_half, max(s.radii - s.border_width, 0.0));
        }
        border *= 1.0 - inside;
        color = border + color * (1.0 - border.a);
    }
    return color * coverage(p, half_size, s.radii) * clipped;
}

[shader("vertex")]
ShapeVertex tile_vertex(uint vertex : SV_VertexID, uint instance : SV_InstanceID)
{
    uint index = target.first + instance;
    float4 rect = tiles[index].rect;
    float2 local = float2(vertex & 1, vertex >> 1) * rect.zw;
    ShapeVertex result;
    result.position = on_target(rect.xy + local);
    result.local = local;
    result.index = index;
    return result;
}

// The integral of saturate from 0 to x.
float saturated_up_to(float x)
{
    float inside = saturate(x);
    return 0.5 * inside * inside + max(x - 1.0, 0.0);
}

// How much of the pixel is right of the edge, whose ends are from the pixel's top left; below 0
// for one that goes up.
float right_of(float4 edge)
{
    float top = saturate(edge.y);
    float height = saturate(edge.w) - top;
    if (height == 0.0)
    {
        return 0.0;
    }
    float slope = (edge.z - edge.x) / (edge.w - edge.y);
    float x = edge.x + (top - edge.y) * slope;
    float across = height * slope;
    // The difference of the integrals would be lost in rounding for one that is almost upright.
    float left = abs(across) < 1e-2
        ? saturate(x + 0.5 * across)
        : (saturated_up_to(x + across) - saturated_up_to(x)) / across;
    return height * (1.0 - left);
}

[shader("fragment")]
float4 tile_fragment(ShapeVertex v) : SV_Target
{
    Tile tile = tiles[v.index];
    float2 pixel = v.local - 0.5;
    float winding = float(tile.winding);
    for (uint i = 0; i < tile.edge_count; i++)
    {
        winding += right_of(edges[tile.first_edge + i] - pixel.xyxy);
    }
    float covered = tile.is_even_odd != 0
        ? abs(winding - 2.0 * round(winding * 0.5))
        : saturate(abs(winding));
    float4 color = tile.fill;
    if (tile.fill_gradient != NONE)
    {
        color = gradient_color(tile.fill_gradient, tile.from + v.local);
    }
    return color * covered * clip_coverage(v.position.xy, tile.clip);
}

struct SpriteVertex
{
    float4 position : SV_Position;
    float2 local : LOCAL;
    float2 uv : UV;
    nointerpolation uint index : INDEX;
};

[shader("vertex")]
SpriteVertex sprite_vertex(uint vertex : SV_VertexID, uint instance : SV_InstanceID)
{
    uint index = target.first + instance;
    Sprite s = sprites[index];
    float2 corner = float2(vertex & 1, vertex >> 1);
    float2 half_size = s.rect.zw * 0.5;
    float2 from_middle = corner * s.rect.zw - half_size;
    float cosine = cos(s.turn);
    float sine = sin(s.turn);
    float2 turned = float2(
        from_middle.x * cosine - from_middle.y * sine,
        from_middle.x * sine + from_middle.y * cosine);
    SpriteVertex result;
    result.position = on_target(s.rect.xy + half_size + turned);
    result.local = corner * s.rect.zw;
    result.uv = s.uv.xy + corner * s.uv.zw;
    result.index = index;
    return result;
}

float sprite_coverage(Sprite s, SpriteVertex v)
{
    float2 half_size = s.rect.zw * 0.5;
    return clip_coverage(v.position.xy, s.clip) * coverage(v.local - half_size, half_size, s.radii);
}

float4 texel_at(Texture2D<float4> of, float2 uv, float level)
{
    return level < 0.0
        ? of.SampleLevel(nearest_sampler, uv, 0.0)
        : of.SampleLevel(linear_sampler, uv, level);
}

[shader("fragment")]
float4 sprite_fragment(SpriteVertex v) : SV_Target
{
    Sprite s = sprites[v.index];
    float covered = sprite_coverage(s, v);
    float4 texel = texel_at(image, v.uv, s.level);
    if (s.kind == OPAQUE)
    {
        texel.a = 1.0;
    }
    if (s.kind == MASK)
    {
        texel = float4(texel.r);
    }
    else if (s.kind == STRAIGHT)
    {
        texel.rgb *= texel.a;
    }
    return texel * s.color * covered;
}

float3 rgb_of(float y, float cb, float cr, uint kind)
{
    uint coefficients = kind & MATRIX_BITS;
    float2 red_blue = coefficients == BT601 ? float2(0.299, 0.114)
        : coefficients == BT709 ? float2(0.2126, 0.0722)
        : float2(0.2627, 0.0593);
    float r = y + 2.0 * (1.0 - red_blue.x) * cr;
    float b = y + 2.0 * (1.0 - red_blue.y) * cb;
    float g = (y - red_blue.x * r - red_blue.y * b) / (1.0 - red_blue.x - red_blue.y);
    return saturate(float3(r, g, b));
}

[shader("fragment")]
float4 yuv_fragment(SpriteVertex v) : SV_Target
{
    Sprite s = sprites[v.index];
    float2 luma_size;
    float2 chroma_size;
    image.GetDimensions(luma_size.x, luma_size.y);
    chroma.GetDimensions(chroma_size.x, chroma_size.y);
    // How many pixels one of chroma is for. With an odd number of them, the last is for fewer.
    float2 share = round(luma_size / chroma_size);
    float2 at = v.uv * luma_size;
    if ((s.kind & LEFT) != 0)
    {
        at.x += (share.x - 1.0) * 0.5;
    }
    if ((s.kind & TOP) != 0)
    {
        at.y += (share.y - 1.0) * 0.5;
    }
    float2 chroma_uv = at / (share * chroma_size);
    float chroma_level = s.level < 0.0 ? s.level : max(s.level - log2(min(share.x, share.y)), 0.0);

    float y = texel_at(image, v.uv, s.level).r;
    float2 c = texel_at(chroma, chroma_uv, chroma_level).rg;
    if ((s.kind & CR_APART) != 0)
    {
        c.y = texel_at(chroma_apart, chroma_uv, chroma_level).r;
    }
    else if ((s.kind & CR_FIRST) != 0)
    {
        c = c.yx;
    }

    // As if of 8 bits: what is 16 there is 16 << 8 in the wide ones, whose low bits are finer.
    bool wide = (s.kind & WIDE) != 0;
    float unit = wide ? 65535.0 / 256.0 : 255.0;
    y *= unit;
    c = c * unit - 128.0;
    if ((s.kind & FULL_RANGE) != 0)
    {
        // The highest of 10 bits.
        float highest = wide ? 1023.0 / 4.0 : 255.0;
        y /= highest;
        c /= highest;
    }
    else
    {
        y = (y - 16.0) / 219.0;
        c /= 224.0;
    }
    float covered = sprite_coverage(s, v);
    return float4(rgb_of(y, c.x, c.y, s.kind), 1.0) * s.color * covered;
}
