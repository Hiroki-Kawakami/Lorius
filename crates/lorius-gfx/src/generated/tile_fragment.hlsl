#pragma pack_matrix(column_major)
#ifdef SLANG_HLSL_ENABLE_NVAPI
#include "nvHLSLExtns.h"
#endif

#ifndef __DXC_VERSION_MAJOR
// warning X3557: loop doesn't seem to do anything, forcing loop to unroll
#pragma warning(disable : 3557)
#endif

struct Tile_0
{
    float4 rect_0;
    float4 fill_0;
    float2 from_0;
    uint fill_gradient_0;
    uint clip_0;
    uint first_edge_0;
    uint edge_count_0;
    int winding_0;
    uint is_even_odd_0;
};

StructuredBuffer<Tile_0 > tiles_0 : register(t5);

StructuredBuffer<float4 > edges_0 : register(t6);

struct Gradient_0
{
    float4  colors_0[int(4)];
    float4 stops_0;
    float2 start_0;
    float2 along_0;
};

StructuredBuffer<Gradient_0 > gradients_0 : register(t3);

struct Clip_0
{
    float4 rect_1;
    float4 radii_0;
    uint parent_0;
    uint3 padding_0;
};

StructuredBuffer<Clip_0 > clips_0 : register(t1);

float saturated_up_to_0(float x_0)
{
    float inside_0 = saturate(x_0);
    return 0.5f * inside_0 * inside_0 + max(x_0 - 1.0f, 0.0f);
}

float right_of_0(float4 edge_0)
{
    float _S1 = edge_0.y;
    float top_0 = saturate(_S1);
    float _S2 = edge_0.w;
    float height_0 = saturate(_S2) - top_0;
    if(height_0 == 0.0f)
    {
        return 0.0f;
    }
    float _S3 = edge_0.x;
    float slope_0 = (edge_0.z - _S3) / (_S2 - _S1);
    float x_1 = _S3 + (top_0 - _S1) * slope_0;
    float across_0 = height_0 * slope_0;
    float left_0;
    if((abs(across_0)) < 0.0099999997764825821f)
    {
        left_0 = saturate(x_1 + 0.5f * across_0);
    }
    else
    {
        left_0 = (saturated_up_to_0(x_1 + across_0) - saturated_up_to_0(x_1)) / across_0;
    }
    return height_0 * (1.0f - left_0);
}

float4 gradient_color_0(uint index_0, float2 local_0)
{
    float _S4 = dot(local_0 - gradients_0[index_0].start_0, gradients_0[index_0].along_0);
    float4 color_0 = gradients_0[index_0].colors_0[int(0)];
    int i_0 = int(0);
    for(;;)
    {
        if(i_0 < int(3))
        {
        }
        else
        {
            break;
        }
        int _S5 = i_0 + int(1);
        float4 _S6 = lerp(color_0, gradients_0[index_0].colors_0[_S5], (float4)saturate((_S4 - gradients_0[index_0].stops_0[i_0]) / max(gradients_0[index_0].stops_0[_S5] - gradients_0[index_0].stops_0[i_0], 9.99999997475242708e-07f)));
        color_0 = _S6;
        i_0 = _S5;
    }
    return color_0;
}

float rounded_box_0(float2 p_0, float2 half_size_0, float4 radii_1)
{
    float2 side_0;
    if((p_0.x) < 0.0f)
    {
        side_0 = radii_1.xw;
    }
    else
    {
        side_0 = radii_1.yz;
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

float coverage_0(float2 p_1, float2 half_size_1, float4 radii_2)
{
    return saturate(0.5f - rounded_box_0(p_1, half_size_1, radii_2));
}

float clip_coverage_0(float2 pixel_0, uint index_1)
{
    uint _S7 = index_1;
    float covered_0 = 1.0f;
    for(;;)
    {
        if(_S7 != 4294967295U)
        {
        }
        else
        {
            break;
        }
        Clip_0 clip_1 = clips_0.Load(_S7);
        float2 half_size_2 = clip_1.rect_1.zw * 0.5f;
        float covered_1 = covered_0 * coverage_0(pixel_0 - clip_1.rect_1.xy - half_size_2, half_size_2, clip_1.radii_0);
        _S7 = clip_1.parent_0;
        covered_0 = covered_1;
    }
    return covered_0;
}

struct ShapeVertex_0
{
    float4 position_0 : SV_Position;
    float2 local_1 : LOCAL;
    nointerpolation uint index_2 : INDEX;
};

float4 tile_fragment(ShapeVertex_0 v_0) : SV_TARGET
{
    Tile_0 tile_0 = tiles_0.Load(v_0.index_2);
    float2 _S8 = v_0.local_1 - 0.5f;
    float _S9 = float(tile_0.winding_0);
    uint i_1 = 0U;
    float winding_1 = _S9;
    for(;;)
    {
        if(i_1 < (tile_0.edge_count_0))
        {
        }
        else
        {
            break;
        }
        float winding_2 = winding_1 + right_of_0(edges_0.Load(tile_0.first_edge_0 + i_1) - _S8.xyxy);
        i_1 = i_1 + 1U;
        winding_1 = winding_2;
    }
    float covered_2;
    if((tile_0.is_even_odd_0) != 0U)
    {
        covered_2 = abs(winding_1 - 2.0f * round(winding_1 * 0.5f));
    }
    else
    {
        covered_2 = saturate(abs(winding_1));
    }
    float4 color_1;
    if((tile_0.fill_gradient_0) != 4294967295U)
    {
        color_1 = gradient_color_0(tile_0.fill_gradient_0, tile_0.from_0 + v_0.local_1);
    }
    else
    {
        color_1 = tile_0.fill_0;
    }
    return color_1 * covered_2 * clip_coverage_0(v_0.position_0.xy, tile_0.clip_0);
}

