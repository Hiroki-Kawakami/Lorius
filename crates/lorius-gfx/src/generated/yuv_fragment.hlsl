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

Texture2D<float4 > image_0 : register(t8);

Texture2D<float4 > chroma_0 : register(t9);

SamplerState nearest_sampler_0 : register(s1);

SamplerState linear_sampler_0 : register(s0);

Texture2D<float4 > chroma_apart_0 : register(t10);

struct Clip_0
{
    float4 rect_1;
    float4 radii_1;
    uint parent_0;
    uint3 padding_0;
};

StructuredBuffer<Clip_0 > clips_0 : register(t1);

float4 texel_at_0(Texture2D<float4 > of_0, float2 uv_1, float level_1)
{
    float4 _S1;
    if(level_1 < 0.0f)
    {
        _S1 = of_0.SampleLevel(nearest_sampler_0, uv_1, 0.0f);
    }
    else
    {
        _S1 = of_0.SampleLevel(linear_sampler_0, uv_1, level_1);
    }
    return _S1;
}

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
    uint _S2 = index_0;
    float covered_0 = 1.0f;
    for(;;)
    {
        if(_S2 != 4294967295U)
        {
        }
        else
        {
            break;
        }
        Clip_0 clip_1 = clips_0.Load(_S2);
        float2 half_size_2 = clip_1.rect_1.zw * 0.5f;
        float covered_1 = covered_0 * coverage_0(pixel_0 - clip_1.rect_1.xy - half_size_2, half_size_2, clip_1.radii_1);
        _S2 = clip_1.parent_0;
        covered_0 = covered_1;
    }
    return covered_0;
}

struct SpriteVertex_0
{
    float4 position_0 : SV_Position;
    float2 local_0 : LOCAL;
    float2 uv_2 : UV;
    nointerpolation uint index_1 : INDEX;
};

float sprite_coverage_0(Sprite_0 s_0, SpriteVertex_0 v_0)
{
    float2 half_size_3 = s_0.rect_0.zw * 0.5f;
    return clip_coverage_0(v_0.position_0.xy, s_0.clip_0) * coverage_0(v_0.local_0 - half_size_3, half_size_3, s_0.radii_0);
}

float3 rgb_of_0(float y_0, float cb_0, float cr_0, uint kind_1)
{
    uint coefficients_0 = kind_1 & 3U;
    float2 red_blue_0;
    if(coefficients_0 == 0U)
    {
        red_blue_0 = float2(0.29899999499320984f, 0.11400000005960464f);
    }
    else
    {
        if(coefficients_0 == 1U)
        {
            red_blue_0 = float2(0.2125999927520752f, 0.072200000286102295f);
        }
        else
        {
            red_blue_0 = float2(0.26269999146461487f, 0.059300001710653305f);
        }
    }
    float _S3 = red_blue_0.x;
    float _S4 = 1.0f - _S3;
    float r_1 = y_0 + 2.0f * _S4 * cr_0;
    float _S5 = red_blue_0.y;
    float b_0 = y_0 + 2.0f * (1.0f - _S5) * cb_0;
    return saturate(float3(r_1, (y_0 - _S3 * r_1 - _S5 * b_0) / (_S4 - _S5), b_0));
}

float4 yuv_fragment(SpriteVertex_0 v_1) : SV_TARGET
{
    Sprite_0 s_1 = sprites_0.Load(v_1.index_1);
    float2 luma_size_0;
    image_0.GetDimensions(luma_size_0[int(0)], luma_size_0[int(1)]);
    float2 chroma_size_0;
    chroma_0.GetDimensions(chroma_size_0[int(0)], chroma_size_0[int(1)]);
    float2 share_0 = round(luma_size_0 / chroma_size_0);
    float2 at_0 = v_1.uv_2 * luma_size_0;
    if(((s_1.kind_0) & 64U) != 0U)
    {
        at_0[int(0)] = at_0[int(0)] + (share_0.x - 1.0f) * 0.5f;
    }
    if(((s_1.kind_0) & 128U) != 0U)
    {
        at_0[int(1)] = at_0[int(1)] + (share_0.y - 1.0f) * 0.5f;
    }
    float2 chroma_uv_0 = at_0 / (share_0 * chroma_size_0);
    float chroma_level_0;
    if((s_1.level_0) < 0.0f)
    {
        chroma_level_0 = s_1.level_0;
    }
    else
    {
        chroma_level_0 = max(s_1.level_0 - log2(min(share_0.x, share_0.y)), 0.0f);
    }
    float y_1 = texel_at_0(image_0, v_1.uv_2, s_1.level_0).x;
    float2 c_0 = texel_at_0(chroma_0, chroma_uv_0, chroma_level_0).xy;
    if(((s_1.kind_0) & 32U) != 0U)
    {
        c_0[int(1)] = texel_at_0(chroma_apart_0, chroma_uv_0, chroma_level_0).x;
    }
    else
    {
        if(((s_1.kind_0) & 16U) != 0U)
        {
            c_0 = c_0.yx;
        }
    }
    bool wide_0 = ((s_1.kind_0) & 8U) != 0U;
    float unit_0;
    if(wide_0)
    {
        unit_0 = 255.99609375f;
    }
    else
    {
        unit_0 = 255.0f;
    }
    float y_2 = y_1 * unit_0;
    c_0 = c_0 * unit_0 - 128.0f;
    float y_3;
    if(((s_1.kind_0) & 4U) != 0U)
    {
        if(wide_0)
        {
            y_3 = 255.75f;
        }
        else
        {
            y_3 = 255.0f;
        }
        float y_4 = y_2 / y_3;
        c_0 = c_0 / y_3;
        y_3 = y_4;
    }
    else
    {
        float _S6 = (y_2 - 16.0f) / 219.0f;
        c_0 = c_0 / 224.0f;
        y_3 = _S6;
    }
    return float4(rgb_of_0(y_3, c_0.x, c_0.y, s_1.kind_0), 1.0f) * s_1.color_0 * sprite_coverage_0(s_1, v_1);
}

