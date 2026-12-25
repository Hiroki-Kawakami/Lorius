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
struct Sprite_0
{
    float4 rect_0;
    float4 uv_0;
    float4 color_0;
    float4 radii_0;
    uint clip_0;
    uint kind_0;
    uint nearest_0;
    float turn_0;
};

StructuredBuffer<Sprite_0 > sprites_0 : register(t4);

float4 on_target_0(float2 pixel_0)
{
    return float4(pixel_0 / target_0.size_0 * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
}

struct SpriteVertex_0
{
    float4 position_0 : SV_Position;
    float2 local_0 : LOCAL;
    float2 uv_1 : UV;
    nointerpolation uint index_0 : INDEX;
};

SpriteVertex_0 sprite_vertex(uint vertex_0 : SV_VertexID, uint instance_0 : SV_InstanceID)
{
    uint index_1 = target_0.first_0 + instance_0;
    Sprite_0 s_0 = sprites_0.Load(index_1);
    float2 corner_0 = float2(float(vertex_0 & 1U), float(vertex_0 >> int(1)));
    float2 _S1 = s_0.rect_0.zw;
    float2 half_size_0 = _S1 * 0.5f;
    float2 _S2 = corner_0 * _S1;
    float2 from_middle_0 = _S2 - half_size_0;
    float cosine_0 = cos(s_0.turn_0);
    float sine_0 = sin(s_0.turn_0);
    float _S3 = from_middle_0.x;
    float _S4 = from_middle_0.y;
    SpriteVertex_0 result_0;
    result_0.position_0 = on_target_0(s_0.rect_0.xy + half_size_0 + float2(_S3 * cosine_0 - _S4 * sine_0, _S3 * sine_0 + _S4 * cosine_0));
    result_0.local_0 = _S2;
    result_0.uv_1 = s_0.uv_0.xy + corner_0 * s_0.uv_0.zw;
    result_0.index_0 = index_1;
    return result_0;
}

