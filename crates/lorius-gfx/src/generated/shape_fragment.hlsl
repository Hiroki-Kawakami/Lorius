#pragma pack_matrix(column_major)
#ifdef SLANG_HLSL_ENABLE_NVAPI
#include "nvHLSLExtns.h"
#endif

#ifndef __DXC_VERSION_MAJOR
// warning X3557: loop doesn't seem to do anything, forcing loop to unroll
#pragma warning(disable : 3557)
#endif

struct Shape_0
{
    float4 rect_0;
    float4 radii_0;
    float4 fill_0;
    float4 border_0;
    float4 caster_0;
    float border_width_0;
    float sigma_0;
    float2 padding_0;
    uint fill_gradient_0;
    uint border_gradient_0;
    uint clip_0;
    uint kind_0;
};

StructuredBuffer<Shape_0 > shapes_0 : register(t2);

struct Clip_0
{
    float4 rect_1;
    float4 radii_1;
    uint parent_0;
    uint3 padding_1;
};

StructuredBuffer<Clip_0 > clips_0 : register(t1);

struct Gradient_0
{
    float4  colors_0[int(4)];
    float4 stops_0;
    float2 start_0;
    float2 along_0;
};

StructuredBuffer<Gradient_0 > gradients_0 : register(t3);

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

float corner_inset_0(float y_0, float half_height_0, float r_1)
{
    float _S2 = max(abs(y_0) - half_height_0 + r_1, 0.0f);
    return r_1 - sqrt(max(r_1 * r_1 - _S2 * _S2, 0.0f));
}

float gaussian_up_to_0(float x_0, float sigma_1)
{
    float t_0 = x_0 / (sigma_1 * 1.4142135381698608f);
    float s_0;
    if(t_0 < 0.0f)
    {
        s_0 = -1.0f;
    }
    else
    {
        s_0 = 1.0f;
    }
    float a_0 = abs(t_0);
    float d_0 = 1.0f + (0.27839300036430359f + (0.23038899898529053f + (0.00097200000891461968f + 0.07810799777507782f * a_0) * a_0) * a_0) * a_0;
    float d_1 = d_0 * d_0;
    return 0.5f + 0.5f * (s_0 - s_0 / (d_1 * d_1));
}

float blurred_box_0(float2 p_2, float2 half_size_3, float4 radii_4, float sigma_2)
{
    float _S3 = p_2.y;
    float _S4 = half_size_3.y;
    float _S5 = _S3 - _S4;
    float _S6 = _S3 + _S4;
    float low_0 = clamp(-3.0f * sigma_2, _S5, _S6);
    float _S7 = (clamp(3.0f * sigma_2, _S5, _S6) - low_0) / 12.0f;
    int i_0 = int(0);
    float total_0 = 0.0f;
    for(;;)
    {
        if(i_0 < int(12))
        {
        }
        else
        {
            break;
        }
        float offset_0 = low_0 + (float(i_0) + 0.5f) * _S7;
        float y_1 = _S3 - offset_0;
        float2 r_2;
        if(y_1 < 0.0f)
        {
            r_2 = radii_4.xy;
        }
        else
        {
            r_2 = radii_4.wz;
        }
        float _S8 = half_size_3.x;
        float _S9 = p_2.x;
        float total_1 = total_0 + (gaussian_up_to_0(_S9 - (- _S8 + corner_inset_0(y_1, _S4, r_2.x)), sigma_2) - gaussian_up_to_0(_S9 - (_S8 - corner_inset_0(y_1, _S4, r_2.y)), sigma_2)) * exp(- offset_0 * offset_0 / (2.0f * sigma_2 * sigma_2)) * _S7;
        i_0 = i_0 + int(1);
        total_0 = total_1;
    }
    return total_0 / (sigma_2 * 2.5066282749176025f);
}

float4 gradient_color_0(uint index_1, float2 local_0)
{
    float _S10 = dot(local_0 - gradients_0[index_1].start_0, gradients_0[index_1].along_0);
    float4 color_0 = gradients_0[index_1].colors_0[int(0)];
    int i_1 = int(0);
    for(;;)
    {
        if(i_1 < int(3))
        {
        }
        else
        {
            break;
        }
        int _S11 = i_1 + int(1);
        float4 _S12 = lerp(color_0, gradients_0[index_1].colors_0[_S11], (float4)saturate((_S10 - gradients_0[index_1].stops_0[i_1]) / max(gradients_0[index_1].stops_0[_S11] - gradients_0[index_1].stops_0[i_1], 9.99999997475242708e-07f)));
        color_0 = _S12;
        i_1 = _S11;
    }
    return color_0;
}

struct ShapeVertex_0
{
    float4 position_0 : SV_Position;
    float2 local_1 : LOCAL;
    nointerpolation uint index_2 : INDEX;
};

float4 shape_fragment(ShapeVertex_0 v_0) : SV_TARGET
{
    Shape_0 s_1 = shapes_0.Load(v_0.index_2);
    float clipped_0 = clip_coverage_0(v_0.position_0.xy, s_1.clip_0);
    float2 half_size_4 = s_1.rect_0.zw * 0.5f;
    float2 p_3 = v_0.local_1 - half_size_4;
    float shade_0;
    if((s_1.kind_0) != 0U)
    {
        float2 caster_half_0 = s_1.caster_0.zw * 0.5f;
        float2 from_caster_0 = s_1.rect_0.xy + v_0.local_1 - s_1.caster_0.xy - caster_half_0;
        if((s_1.sigma_0) > 0.0f)
        {
            shade_0 = blurred_box_0(from_caster_0, caster_half_0, s_1.radii_0, s_1.sigma_0);
        }
        else
        {
            shade_0 = coverage_0(from_caster_0, caster_half_0, s_1.radii_0);
        }
        if((s_1.kind_0) == 2U)
        {
            shade_0 = (1.0f - shade_0) * coverage_0(p_3, half_size_4, s_1.radii_0);
        }
        else
        {
        }
        return s_1.fill_0 * shade_0 * clipped_0;
    }
    float4 color_1;
    if((s_1.fill_gradient_0) != 4294967295U)
    {
        color_1 = gradient_color_0(s_1.fill_gradient_0, v_0.local_1);
    }
    else
    {
        color_1 = s_1.fill_0;
    }
    if((s_1.border_width_0) > 0.0f)
    {
        float4 border_1;
        if((s_1.border_gradient_0) != 4294967295U)
        {
            border_1 = gradient_color_0(s_1.border_gradient_0, v_0.local_1);
        }
        else
        {
            border_1 = s_1.border_0;
        }
        float2 inner_half_0 = half_size_4 - s_1.border_width_0;
        if((min(inner_half_0.x, inner_half_0.y)) > 0.0f)
        {
            shade_0 = coverage_0(p_3, inner_half_0, max(s_1.radii_0 - s_1.border_width_0, (float4)0.0f));
        }
        else
        {
            shade_0 = 0.0f;
        }
        float4 border_2 = border_1 * (1.0f - shade_0);
        color_1 = border_2 + color_1 * (1.0f - border_2.w);
    }
    else
    {
    }
    return color_1 * coverage_0(p_3, half_size_4, s_1.radii_0) * clipped_0;
}

