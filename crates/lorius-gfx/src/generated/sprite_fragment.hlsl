#pragma pack_matrix(column_major)
#ifdef SLANG_HLSL_ENABLE_NVAPI
#include "nvHLSLExtns.h"
#endif

#ifndef __DXC_VERSION_MAJOR
// warning X3557: loop doesn't seem to do anything, forcing loop to unroll
#pragma warning(disable : 3557)
#endif

struct Sprite_0
{
    float4 rect_0;
    float4 uv_0;
    float4 color_0;
    float4 radii_0;
    uint clip_0;
    uint kind_0;
    float level_0;
    float turn_0;
};

StructuredBuffer<Sprite_0 > sprites_0 : register(t4);

struct Clip_0
{
    float4 rect_1;
    float4 radii_1;
    uint parent_0;
    uint3 padding_0;
};

StructuredBuffer<Clip_0 > clips_0 : register(t1);

SamplerState nearest_sampler_0 : register(s1);

SamplerState linear_sampler_0 : register(s0);

Texture2D<float4 > image_0 : register(t8);

float rounded_box_0(float2 p_0, float2 half_size_0, float4 radii_2)
{
    float2 side_0;
    if((p_0.x) < 0.0f)
    {
        side_0 = radii_2.xw;
    }
    else
    {
        side_0 = radii_2.yz;
    }
    float r_0;
    if((p_0.y) < 0.0f)
    {
        r_0 = side_0.x;
    }
    else
    {
        r_0 = side_0.y;
    }
    float2 q_0 = abs(p_0) - half_size_0 + r_0;
    return length(max(q_0, (float2)0.0f)) + min(max(q_0.x, q_0.y), 0.0f) - r_0;
}

float coverage_0(float2 p_1, float2 half_size_1, float4 radii_3)
{
    return saturate(0.5f - rounded_box_0(p_1, half_size_1, radii_3));
}

float clip_coverage_0(float2 pixel_0, uint index_0)
{
    uint _S1 = index_0;
    float covered_0 = 1.0f;
    for(;;)
    {
        if(_S1 != 4294967295U)
        {
        }
        else
        {
            break;
        }
        Clip_0 clip_1 = clips_0.Load(_S1);
        float2 half_size_2 = clip_1.rect_1.zw * 0.5f;
        float covered_1 = covered_0 * coverage_0(pixel_0 - clip_1.rect_1.xy - half_size_2, half_size_2, clip_1.radii_1);
        _S1 = clip_1.parent_0;
        covered_0 = covered_1;
    }
    return covered_0;
}

struct SpriteVertex_0
{
    float4 position_0 : SV_Position;
    float2 local_0 : LOCAL;
    float2 uv_1 : UV;
    nointerpolation uint index_1 : INDEX;
};

float sprite_coverage_0(Sprite_0 s_0, SpriteVertex_0 v_0)
{
    float2 half_size_3 = s_0.rect_0.zw * 0.5f;
    return clip_coverage_0(v_0.position_0.xy, s_0.clip_0) * coverage_0(v_0.local_0 - half_size_3, half_size_3, s_0.radii_0);
}

float4 texel_at_0(Texture2D<float4 > of_0, float2 uv_2, float level_1)
{
    float4 _S2;
    if(level_1 < 0.0f)
    {
        _S2 = of_0.SampleLevel(nearest_sampler_0, uv_2, 0.0f);
    }
    else
    {
        _S2 = of_0.SampleLevel(linear_sampler_0, uv_2, level_1);
    }
    return _S2;
}

float4 sprite_fragment(SpriteVertex_0 v_1) : SV_TARGET
{
    Sprite_0 s_1 = sprites_0.Load(v_1.index_1);
    float covered_2 = sprite_coverage_0(s_1, v_1);
    float4 texel_0 = texel_at_0(image_0, v_1.uv_1, s_1.level_0);
    if((s_1.kind_0) == 3U)
    {
        texel_0[int(3)] = 1.0f;
    }
    if((s_1.kind_0) == 0U)
    {
        texel_0 = (float4)texel_0.x;
    }
    else
    {
        if((s_1.kind_0) == 1U)
        {
            texel_0.xyz = texel_0.xyz * texel_0.w;
        }
    }
    return texel_0 * s_1.color_0 * covered_2;
}

