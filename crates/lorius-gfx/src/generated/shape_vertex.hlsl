#pragma pack_matrix(column_major)
#ifdef SLANG_HLSL_ENABLE_NVAPI
#include "nvHLSLExtns.h"
#endif

#ifndef __DXC_VERSION_MAJOR
// warning X3557: loop doesn't seem to do anything, forcing loop to unroll
#pragma warning(disable : 3557)
#endif

struct Target_0
{
    float2 size_0;
    uint first_0;
    uint padding_0;
};

cbuffer target_0 : register(b0)
{
    Target_0 target_0;
}
struct Shape_0
{
    float4 rect_0;
    float4 radii_0;
    float4 fill_0;
    float4 border_0;
    float4 caster_0;
    float border_width_0;
    float sigma_0;
    float2 padding_1;
    uint fill_gradient_0;
    uint border_gradient_0;
    uint clip_0;
    uint kind_0;
};

StructuredBuffer<Shape_0 > shapes_0 : register(t2);

float4 on_target_0(float2 pixel_0)
{
    return float4(pixel_0 / target_0.size_0 * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
}

struct ShapeVertex_0
{
    float4 position_0 : SV_Position;
    float2 local_0 : LOCAL;
    nointerpolation uint index_0 : INDEX;
};

ShapeVertex_0 shape_vertex(uint vertex_0 : SV_VertexID, uint instance_0 : SV_InstanceID)
{
    uint index_1 = target_0.first_0 + instance_0;
    Shape_0 _S1 = shapes_0.Load(index_1);
    float2 local_1 = float2(float(vertex_0 & 1U), float(vertex_0 >> int(1))) * _S1.rect_0.zw;
    ShapeVertex_0 result_0;
    result_0.position_0 = on_target_0(_S1.rect_0.xy + local_1);
    result_0.local_0 = local_1;
    result_0.index_0 = index_1;
    return result_0;
}

