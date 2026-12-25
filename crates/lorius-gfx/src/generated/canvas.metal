#include <metal_stdlib>
#include <metal_math>
#include <metal_texture>
using namespace metal;
struct Target_0
{
    float2 size_0;
    uint first_0;
    uint padding_0;
};

struct Shape_natural_0
{
    packed_float4 rect_0;
    packed_float4 radii_0;
    packed_float4 fill_0;
    packed_float4 border_0;
    packed_float4 caster_0;
    float border_width_0;
    float sigma_0;
    packed_float2 padding_1;
    uint fill_gradient_0;
    uint border_gradient_0;
    uint clip_0;
    uint kind_0;
};

struct Clip_natural_0
{
    packed_float4 rect_1;
    packed_float4 radii_1;
    uint parent_0;
    packed_uint3 padding_2;
};

struct _Array_natural_vectorx3Cfloatx2C4x3E4_0
{
    array<packed_float4, int(4)> data_0;
};

struct Gradient_natural_0
{
    _Array_natural_vectorx3Cfloatx2C4x3E4_0 colors_0;
    packed_float4 stops_0;
    packed_float2 start_0;
    packed_float2 along_0;
};

struct Sprite_natural_0
{
    packed_float4 rect_2;
    packed_float4 uv_0;
    packed_float4 color_0;
    packed_float4 radii_2;
    uint clip_1;
    uint kind_1;
    uint nearest_0;
    float turn_0;
};

struct KernelContext_0
{
    Target_0 constant* target_0;
    Shape_natural_0 device* shapes_0;
    Clip_natural_0 device* clips_0;
    Gradient_natural_0 device* gradients_0;
    Sprite_natural_0 device* sprites_0;
    texture2d<float, access::sample> image_0;
    sampler nearest_sampler_0;
    sampler linear_sampler_0;
};

float4 on_target_0(float2 pixel_0, KernelContext_0 thread* kernelContext_0)
{
    return float4(pixel_0 / kernelContext_0->target_0->size_0 * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
}

float rounded_box_0(float2 p_0, float2 half_size_0, float4 radii_3)
{
    float2 side_0;
    if((p_0.x) < 0.0f)
    {
        side_0 = radii_3.xw;
    }
    else
    {
        side_0 = radii_3.yz;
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
    float2 q_0 = abs(p_0) - half_size_0 + float2(r_0) ;
    return length(max(q_0, float2(0.0f) )) + min(max(q_0.x, q_0.y), 0.0f) - r_0;
}

float coverage_0(float2 p_1, float2 half_size_1, float4 radii_4)
{
    return saturate(0.5f - rounded_box_0(p_1, half_size_1, radii_4));
}

float clip_coverage_0(float2 pixel_1, uint index_0, KernelContext_0 thread* kernelContext_1)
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
        Clip_natural_0 clip_2 = kernelContext_1->clips_0[_S1];
        float4 _S2 = float4(clip_2.rect_1) ;
        float2 half_size_2 = _S2.zw * float2(0.5f) ;
        float covered_1 = covered_0 * coverage_0(pixel_1 - _S2.xy - half_size_2, half_size_2, float4(clip_2.radii_1) );
        _S1 = clip_2.parent_0;
        covered_0 = covered_1;
    }
    return covered_0;
}

float corner_inset_0(float y_0, float half_height_0, float r_1)
{
    float _S3 = max(abs(y_0) - half_height_0 + r_1, 0.0f);
    return r_1 - sqrt(max(r_1 * r_1 - _S3 * _S3, 0.0f));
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

float blurred_box_0(float2 p_2, float2 half_size_3, float4 radii_5, float sigma_2)
{
    float _S4 = p_2.y;
    float _S5 = half_size_3.y;
    float _S6 = _S4 - _S5;
    float _S7 = _S4 + _S5;
    float low_0 = clamp(-3.0f * sigma_2, _S6, _S7);
    float _S8 = (clamp(3.0f * sigma_2, _S6, _S7) - low_0) / 12.0f;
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
        float offset_0 = low_0 + (float(i_0) + 0.5f) * _S8;
        float y_1 = _S4 - offset_0;
        float2 r_2;
        if(y_1 < 0.0f)
        {
            r_2 = radii_5.xy;
        }
        else
        {
            r_2 = radii_5.wz;
        }
        float _S9 = half_size_3.x;
        float _S10 = p_2.x;
        float total_1 = total_0 + (gaussian_up_to_0(_S10 - (- _S9 + corner_inset_0(y_1, _S5, r_2.x)), sigma_2) - gaussian_up_to_0(_S10 - (_S9 - corner_inset_0(y_1, _S5, r_2.y)), sigma_2)) * exp(- offset_0 * offset_0 / (2.0f * sigma_2 * sigma_2)) * _S8;
        i_0 = i_0 + int(1);
        total_0 = total_1;
    }
    return total_0 / (sigma_2 * 2.5066282749176025f);
}

float4 gradient_color_0(uint index_1, float2 local_0, KernelContext_0 thread* kernelContext_2)
{
    Gradient_natural_0 device* _S11 = kernelContext_2->gradients_0+index_1;
    float _S12 = dot(local_0 - float2(_S11->start_0) , float2(_S11->along_0) );
    float4 color_1 = float4((&_S11->colors_0)->data_0[int(0)]) ;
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
        int _S13 = i_1 + int(1);
        float4 _S14 = float4(_S11->stops_0) ;
        float4 _S15 = mix(color_1, float4((&_S11->colors_0)->data_0[_S13]) , float4(saturate((_S12 - _S14[i_1]) / max(_S14[_S13] - _S14[i_1], 9.99999997475242708e-07f))) );
        color_1 = _S15;
        i_1 = _S13;
    }
    return color_1;
}

struct pixelOutput_0
{
    float4 output_0 [[color(0)]];
};

struct pixelInput_0
{
    float2 local_1 [[user(LOCAL)]];
    [[flat]] uint index_2 [[user(INDEX)]];
};

[[fragment]] pixelOutput_0 shape_fragment(pixelInput_0 _S16 [[stage_in]], float4 position_0 [[position]], Target_0 constant* target_1 [[buffer(0)]], Shape_natural_0 device* shapes_1 [[buffer(2)]], Clip_natural_0 device* clips_1 [[buffer(1)]], Gradient_natural_0 device* gradients_1 [[buffer(3)]], Sprite_natural_0 device* sprites_1 [[buffer(4)]], texture2d<float, access::sample> image_1 [[texture(8)]], sampler nearest_sampler_1 [[sampler(1)]], sampler linear_sampler_1 [[sampler(0)]])
{
    thread KernelContext_0 kernelContext_3;
    (&kernelContext_3)->target_0 = target_1;
    (&kernelContext_3)->shapes_0 = shapes_1;
    (&kernelContext_3)->clips_0 = clips_1;
    (&kernelContext_3)->gradients_0 = gradients_1;
    (&kernelContext_3)->sprites_0 = sprites_1;
    (&kernelContext_3)->image_0 = image_1;
    (&kernelContext_3)->nearest_sampler_0 = nearest_sampler_1;
    (&kernelContext_3)->linear_sampler_0 = linear_sampler_1;
    Shape_natural_0 s_1 = shapes_1[_S16.index_2];
    float _S17 = clip_coverage_0(position_0.xy, s_1.clip_0, &kernelContext_3);
    float4 _S18 = float4(s_1.rect_0) ;
    float2 _S19 = float2(0.5f) ;
    float2 half_size_4 = _S18.zw * _S19;
    float2 p_3 = _S16.local_1 - half_size_4;
    float shade_0;
    if((s_1.kind_0) != 0U)
    {
        float4 _S20 = float4(s_1.caster_0) ;
        float2 caster_half_0 = _S20.zw * _S19;
        float2 from_caster_0 = _S18.xy + _S16.local_1 - _S20.xy - caster_half_0;
        if((s_1.sigma_0) > 0.0f)
        {
            shade_0 = blurred_box_0(from_caster_0, caster_half_0, float4(s_1.radii_0) , s_1.sigma_0);
        }
        else
        {
            shade_0 = coverage_0(from_caster_0, caster_half_0, float4(s_1.radii_0) );
        }
        if((s_1.kind_0) == 2U)
        {
            shade_0 = (1.0f - shade_0) * coverage_0(p_3, half_size_4, float4(s_1.radii_0) );
        }
        pixelOutput_0 _S21 = { float4(s_1.fill_0)  * float4(shade_0)  * float4(_S17)  };
        return _S21;
    }
    float4 _S22 = float4(s_1.fill_0) ;
    float4 color_2;
    if((s_1.fill_gradient_0) != 4294967295U)
    {
        float4 _S23 = gradient_color_0(s_1.fill_gradient_0, _S16.local_1, &kernelContext_3);
        color_2 = _S23;
    }
    else
    {
        color_2 = _S22;
    }
    if((s_1.border_width_0) > 0.0f)
    {
        float4 _S24 = float4(s_1.border_0) ;
        float4 border_1;
        if((s_1.border_gradient_0) != 4294967295U)
        {
            float4 _S25 = gradient_color_0(s_1.border_gradient_0, _S16.local_1, &kernelContext_3);
            border_1 = _S25;
        }
        else
        {
            border_1 = _S24;
        }
        float2 inner_half_0 = half_size_4 - float2(s_1.border_width_0) ;
        if((min(inner_half_0.x, inner_half_0.y)) > 0.0f)
        {
            shade_0 = coverage_0(p_3, inner_half_0, max(float4(s_1.radii_0)  - float4(s_1.border_width_0) , float4(0.0f) ));
        }
        else
        {
            shade_0 = 0.0f;
        }
        float4 border_2 = border_1 * float4((1.0f - shade_0)) ;
        color_2 = border_2 + color_2 * float4((1.0f - border_2.w)) ;
    }
    pixelOutput_0 _S26 = { color_2 * float4(coverage_0(p_3, half_size_4, float4(s_1.radii_0) ))  * float4(_S17)  };
    return _S26;
}

struct pixelOutput_1
{
    float4 output_1 [[color(0)]];
};

struct pixelInput_1
{
    float2 local_2 [[user(LOCAL)]];
    float2 uv_1 [[user(UV)]];
    [[flat]] uint index_3 [[user(INDEX)]];
};

[[fragment]] pixelOutput_1 sprite_fragment(pixelInput_1 _S27 [[stage_in]], float4 position_1 [[position]], Target_0 constant* target_2 [[buffer(0)]], Shape_natural_0 device* shapes_2 [[buffer(2)]], Clip_natural_0 device* clips_2 [[buffer(1)]], Gradient_natural_0 device* gradients_2 [[buffer(3)]], Sprite_natural_0 device* sprites_2 [[buffer(4)]], texture2d<float, access::sample> image_2 [[texture(8)]], sampler nearest_sampler_2 [[sampler(1)]], sampler linear_sampler_2 [[sampler(0)]])
{
    thread KernelContext_0 kernelContext_4;
    (&kernelContext_4)->target_0 = target_2;
    (&kernelContext_4)->shapes_0 = shapes_2;
    (&kernelContext_4)->clips_0 = clips_2;
    (&kernelContext_4)->gradients_0 = gradients_2;
    (&kernelContext_4)->sprites_0 = sprites_2;
    (&kernelContext_4)->image_0 = image_2;
    (&kernelContext_4)->nearest_sampler_0 = nearest_sampler_2;
    (&kernelContext_4)->linear_sampler_0 = linear_sampler_2;
    Sprite_natural_0 s_2 = sprites_2[_S27.index_3];
    float2 half_size_5 = (float4(s_2.rect_2) ).zw * float2(0.5f) ;
    float _S28 = clip_coverage_0(position_1.xy, s_2.clip_1, &kernelContext_4);
    float covered_2 = _S28 * coverage_0(_S27.local_2 - half_size_5, half_size_5, float4(s_2.radii_2) );
    thread float4 texel_0;
    float4 _S29;
    if((s_2.nearest_0) != 0U)
    {
        _S29 = (((&kernelContext_4)->image_0).sample(((&kernelContext_4)->nearest_sampler_0), (_S27.uv_1), level((0.0f))));
    }
    else
    {
        _S29 = (((&kernelContext_4)->image_0).sample(((&kernelContext_4)->linear_sampler_0), (_S27.uv_1), level((0.0f))));
    }
    texel_0 = _S29;
    if((s_2.kind_1) == 0U)
    {
        texel_0 = float4(texel_0.x) ;
    }
    else
    {
        if((s_2.kind_1) == 1U)
        {
            texel_0.xyz = texel_0.xyz * float3(texel_0.w) ;
        }
    }
    pixelOutput_1 _S30 = { texel_0 * float4(s_2.color_0)  * float4(covered_2)  };
    return _S30;
}

struct shape_vertex_Result_0
{
    float4 position_2 [[position]];
    float2 local_3 [[user(LOCAL)]];
    uint index_4 [[user(INDEX)]];
};

struct ShapeVertex_0
{
    float4 position_3;
    float2 local_4;
    [[flat]] uint index_5;
};

[[vertex]] shape_vertex_Result_0 shape_vertex(uint vertex_0 [[vertex_id]], uint instance_0 [[instance_id]], uint base_instance_0 [[base_instance]], Target_0 constant* target_3 [[buffer(0)]], Shape_natural_0 device* shapes_3 [[buffer(2)]], Clip_natural_0 device* clips_3 [[buffer(1)]], Gradient_natural_0 device* gradients_3 [[buffer(3)]], Sprite_natural_0 device* sprites_3 [[buffer(4)]], texture2d<float, access::sample> image_3 [[texture(8)]], sampler nearest_sampler_3 [[sampler(1)]], sampler linear_sampler_3 [[sampler(0)]])
{
    thread KernelContext_0 kernelContext_5;
    (&kernelContext_5)->target_0 = target_3;
    (&kernelContext_5)->shapes_0 = shapes_3;
    (&kernelContext_5)->clips_0 = clips_3;
    (&kernelContext_5)->gradients_0 = gradients_3;
    (&kernelContext_5)->sprites_0 = sprites_3;
    (&kernelContext_5)->image_0 = image_3;
    (&kernelContext_5)->nearest_sampler_0 = nearest_sampler_3;
    (&kernelContext_5)->linear_sampler_0 = linear_sampler_3;
    uint index_6 = target_3->first_0 + (instance_0 - base_instance_0);
    float4 _S31 = float4(shapes_3[index_6].rect_0) ;
    float2 local_5 = float2(float(vertex_0 & 1U), float(vertex_0 >> 1U)) * _S31.zw;
    thread ShapeVertex_0 result_0;
    float4 _S32 = on_target_0(_S31.xy + local_5, &kernelContext_5);
    (&result_0)->position_3 = _S32;
    (&result_0)->local_4 = local_5;
    (&result_0)->index_5 = index_6;
    thread shape_vertex_Result_0 _S33;
    (&_S33)->position_2 = result_0.position_3;
    (&_S33)->local_3 = result_0.local_4;
    (&_S33)->index_4 = result_0.index_5;
    return _S33;
}

struct sprite_vertex_Result_0
{
    float4 position_4 [[position]];
    float2 local_6 [[user(LOCAL)]];
    float2 uv_2 [[user(UV)]];
    uint index_7 [[user(INDEX)]];
};

struct SpriteVertex_0
{
    float4 position_5;
    float2 local_7;
    float2 uv_3;
    [[flat]] uint index_8;
};

[[vertex]] sprite_vertex_Result_0 sprite_vertex(uint vertex_1 [[vertex_id]], uint instance_1 [[instance_id]], uint base_instance_1 [[base_instance]], Target_0 constant* target_4 [[buffer(0)]], Shape_natural_0 device* shapes_4 [[buffer(2)]], Clip_natural_0 device* clips_4 [[buffer(1)]], Gradient_natural_0 device* gradients_4 [[buffer(3)]], Sprite_natural_0 device* sprites_4 [[buffer(4)]], texture2d<float, access::sample> image_4 [[texture(8)]], sampler nearest_sampler_4 [[sampler(1)]], sampler linear_sampler_4 [[sampler(0)]])
{
    thread KernelContext_0 kernelContext_6;
    (&kernelContext_6)->target_0 = target_4;
    (&kernelContext_6)->shapes_0 = shapes_4;
    (&kernelContext_6)->clips_0 = clips_4;
    (&kernelContext_6)->gradients_0 = gradients_4;
    (&kernelContext_6)->sprites_0 = sprites_4;
    (&kernelContext_6)->image_0 = image_4;
    (&kernelContext_6)->nearest_sampler_0 = nearest_sampler_4;
    (&kernelContext_6)->linear_sampler_0 = linear_sampler_4;
    uint index_9 = target_4->first_0 + (instance_1 - base_instance_1);
    Sprite_natural_0 s_3 = sprites_4[index_9];
    float2 corner_0 = float2(float(vertex_1 & 1U), float(vertex_1 >> 1U));
    float4 _S34 = float4(s_3.rect_2) ;
    float2 _S35 = _S34.zw;
    float2 half_size_6 = _S35 * float2(0.5f) ;
    float2 _S36 = corner_0 * _S35;
    float2 from_middle_0 = _S36 - half_size_6;
    float cosine_0 = cos(s_3.turn_0);
    float sine_0 = sin(s_3.turn_0);
    float _S37 = from_middle_0.x;
    float _S38 = from_middle_0.y;
    thread SpriteVertex_0 result_1;
    float4 _S39 = on_target_0(_S34.xy + half_size_6 + float2(_S37 * cosine_0 - _S38 * sine_0, _S37 * sine_0 + _S38 * cosine_0), &kernelContext_6);
    (&result_1)->position_5 = _S39;
    (&result_1)->local_7 = _S36;
    float4 _S40 = float4(s_3.uv_0) ;
    (&result_1)->uv_3 = _S40.xy + corner_0 * _S40.zw;
    (&result_1)->index_8 = index_9;
    thread sprite_vertex_Result_0 _S41;
    (&_S41)->position_4 = result_1.position_5;
    (&_S41)->local_6 = result_1.local_7;
    (&_S41)->uv_2 = result_1.uv_3;
    (&_S41)->index_7 = result_1.index_8;
    return _S41;
}

