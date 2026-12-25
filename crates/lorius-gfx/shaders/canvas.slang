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
    uint nearest;
    // Clockwise around the middle of the rect, in radians.
    float turn;
};

[[vk::binding(0)]] ConstantBuffer<Target> target : register(b0);
[[vk::binding(1)]] StructuredBuffer<Clip> clips : register(t1);
[[vk::binding(2)]] StructuredBuffer<Shape> shapes : register(t2);
[[vk::binding(3)]] StructuredBuffer<Gradient> gradients : register(t3);
[[vk::binding(4)]] StructuredBuffer<Sprite> sprites : register(t4);
[[vk::binding(8)]] Texture2D<float4> image : register(t8);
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

[shader("fragment")]
float4 sprite_fragment(SpriteVertex v) : SV_Target
{
    Sprite s = sprites[v.index];
    float2 half_size = s.rect.zw * 0.5;
    float covered = clip_coverage(v.position.xy, s.clip) * coverage(v.local - half_size, half_size, s.radii);
    float4 texel = s.nearest != 0
        ? image.SampleLevel(nearest_sampler, v.uv, 0.0)
        : image.SampleLevel(linear_sampler, v.uv, 0.0);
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
