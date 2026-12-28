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

struct Tile_natural_0
{
    packed_float4 rect_2;
    packed_float4 fill_1;
    packed_float2 from_0;
    uint fill_gradient_1;
    uint clip_1;
    uint first_edge_0;
    uint edge_count_0;
    int winding_0;
    uint is_even_odd_0;
};

struct Sprite_natural_0
{
    packed_float4 rect_3;
    packed_float4 uv_0;
    packed_float4 color_0;
    packed_float4 radii_2;
    uint clip_2;
    uint kind_1;
    float level_0;
    float turn_0;
};

struct KernelContext_0
{
    Target_0 constant* target_0;
    Shape_natural_0 device* shapes_0;
    Clip_natural_0 device* clips_0;
    Gradient_natural_0 device* gradients_0;
    Tile_natural_0 device* tiles_0;
    packed_float4 device* edges_0;
    Sprite_natural_0 device* sprites_0;
    sampler nearest_sampler_0;
    sampler linear_sampler_0;
    texture2d<float, access::sample> image_0;
    texture2d<float, access::sample> chroma_0;
    texture2d<float, access::sample> chroma_apart_0;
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
        Clip_natural_0 clip_3 = kernelContext_1->clips_0[_S1];
        float4 _S2 = float4(clip_3.rect_1) ;
        float2 half_size_2 = _S2.zw * float2(0.5f) ;
        float covered_1 = covered_0 * coverage_0(pixel_1 - _S2.xy - half_size_2, half_size_2, float4(clip_3.radii_1) );
        _S1 = clip_3.parent_0;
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

[[fragment]] pixelOutput_0 shape_fragment(pixelInput_0 _S16 [[stage_in]], float4 position_0 [[position]], Target_0 constant* target_1 [[buffer(0)]], Shape_natural_0 device* shapes_1 [[buffer(2)]], Clip_natural_0 device* clips_1 [[buffer(1)]], Gradient_natural_0 device* gradients_1 [[buffer(3)]], Tile_natural_0 device* tiles_1 [[buffer(5)]], packed_float4 device* edges_1 [[buffer(6)]], Sprite_natural_0 device* sprites_1 [[buffer(4)]], sampler nearest_sampler_1 [[sampler(1)]], sampler linear_sampler_1 [[sampler(0)]], texture2d<float, access::sample> image_1 [[texture(8)]], texture2d<float, access::sample> chroma_1 [[texture(9)]], texture2d<float, access::sample> chroma_apart_1 [[texture(10)]])
{
    thread KernelContext_0 kernelContext_3;
    (&kernelContext_3)->target_0 = target_1;
    (&kernelContext_3)->shapes_0 = shapes_1;
    (&kernelContext_3)->clips_0 = clips_1;
    (&kernelContext_3)->gradients_0 = gradients_1;
    (&kernelContext_3)->tiles_0 = tiles_1;
    (&kernelContext_3)->edges_0 = edges_1;
    (&kernelContext_3)->sprites_0 = sprites_1;
    (&kernelContext_3)->nearest_sampler_0 = nearest_sampler_1;
    (&kernelContext_3)->linear_sampler_0 = linear_sampler_1;
    (&kernelContext_3)->image_0 = image_1;
    (&kernelContext_3)->chroma_0 = chroma_1;
    (&kernelContext_3)->chroma_apart_0 = chroma_apart_1;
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

float saturated_up_to_0(float x_1)
{
    float inside_0 = saturate(x_1);
    return 0.5f * inside_0 * inside_0 + max(x_1 - 1.0f, 0.0f);
}

float right_of_0(float4 edge_0)
{
    float _S27 = edge_0.y;
    float top_0 = saturate(_S27);
    float _S28 = edge_0.w;
    float height_0 = saturate(_S28) - top_0;
    if(height_0 == 0.0f)
    {
        return 0.0f;
    }
    float _S29 = edge_0.x;
    float slope_0 = (edge_0.z - _S29) / (_S28 - _S27);
    float x_2 = _S29 + (top_0 - _S27) * slope_0;
    float across_0 = height_0 * slope_0;
    float left_0;
    if((abs(across_0)) < 0.0099999997764825821f)
    {
        left_0 = saturate(x_2 + 0.5f * across_0);
    }
    else
    {
        left_0 = (saturated_up_to_0(x_2 + across_0) - saturated_up_to_0(x_2)) / across_0;
    }
    return height_0 * (1.0f - left_0);
}

struct pixelOutput_1
{
    float4 output_1 [[color(0)]];
};

struct pixelInput_1
{
    float2 local_2 [[user(LOCAL)]];
    [[flat]] uint index_3 [[user(INDEX)]];
};

[[fragment]] pixelOutput_1 tile_fragment(pixelInput_1 _S30 [[stage_in]], float4 position_1 [[position]], Target_0 constant* target_2 [[buffer(0)]], Shape_natural_0 device* shapes_2 [[buffer(2)]], Clip_natural_0 device* clips_2 [[buffer(1)]], Gradient_natural_0 device* gradients_2 [[buffer(3)]], Tile_natural_0 device* tiles_2 [[buffer(5)]], packed_float4 device* edges_2 [[buffer(6)]], Sprite_natural_0 device* sprites_2 [[buffer(4)]], sampler nearest_sampler_2 [[sampler(1)]], sampler linear_sampler_2 [[sampler(0)]], texture2d<float, access::sample> image_2 [[texture(8)]], texture2d<float, access::sample> chroma_2 [[texture(9)]], texture2d<float, access::sample> chroma_apart_2 [[texture(10)]])
{
    thread KernelContext_0 kernelContext_4;
    (&kernelContext_4)->target_0 = target_2;
    (&kernelContext_4)->shapes_0 = shapes_2;
    (&kernelContext_4)->clips_0 = clips_2;
    (&kernelContext_4)->gradients_0 = gradients_2;
    (&kernelContext_4)->tiles_0 = tiles_2;
    (&kernelContext_4)->edges_0 = edges_2;
    (&kernelContext_4)->sprites_0 = sprites_2;
    (&kernelContext_4)->nearest_sampler_0 = nearest_sampler_2;
    (&kernelContext_4)->linear_sampler_0 = linear_sampler_2;
    (&kernelContext_4)->image_0 = image_2;
    (&kernelContext_4)->chroma_0 = chroma_2;
    (&kernelContext_4)->chroma_apart_0 = chroma_apart_2;
    Tile_natural_0 tile_0 = tiles_2[_S30.index_3];
    float2 _S31 = _S30.local_2 - float2(0.5f) ;
    float _S32 = float(tile_0.winding_0);
    uint i_2 = 0U;
    float winding_1 = _S32;
    for(;;)
    {
        if(i_2 < (tile_0.edge_count_0))
        {
        }
        else
        {
            break;
        }
        float winding_2 = winding_1 + right_of_0(float4(*((&kernelContext_4)->edges_0+(tile_0.first_edge_0 + i_2)))  - _S31.xyxy);
        i_2 = i_2 + 1U;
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
    float4 _S33 = float4(tile_0.fill_1) ;
    float4 color_3;
    if((tile_0.fill_gradient_1) != 4294967295U)
    {
        float4 _S34 = gradient_color_0(tile_0.fill_gradient_1, float2(tile_0.from_0)  + _S30.local_2, &kernelContext_4);
        color_3 = _S34;
    }
    else
    {
        color_3 = _S33;
    }
    float4 _S35 = color_3 * float4(covered_2) ;
    float _S36 = clip_coverage_0(position_1.xy, tile_0.clip_1, &kernelContext_4);
    pixelOutput_1 _S37 = { _S35 * float4(_S36)  };
    return _S37;
}

struct SpriteVertex_0
{
    float4 position_2;
    float2 local_3;
    float2 uv_1;
    [[flat]] uint index_4;
};

float sprite_coverage_0(const Sprite_natural_0 thread* s_2, const SpriteVertex_0 thread* v_0, KernelContext_0 thread* kernelContext_5)
{
    float2 half_size_5 = (float4(s_2->rect_3) ).zw * float2(0.5f) ;
    float _S38 = clip_coverage_0(v_0->position_2.xy, s_2->clip_2, kernelContext_5);
    return _S38 * coverage_0(v_0->local_3 - half_size_5, half_size_5, float4(s_2->radii_2) );
}

float4 texel_at_0(texture2d<float, access::sample> of_0, float2 uv_2, float level_1, KernelContext_0 thread* kernelContext_6)
{
    float4 _S39;
    if(level_1 < 0.0f)
    {
        _S39 = ((of_0).sample((kernelContext_6->nearest_sampler_0), (uv_2), level((0.0f))));
    }
    else
    {
        _S39 = ((of_0).sample((kernelContext_6->linear_sampler_0), (uv_2), level((level_1))));
    }
    return _S39;
}

struct pixelOutput_2
{
    float4 output_2 [[color(0)]];
};

struct pixelInput_2
{
    float2 local_4 [[user(LOCAL)]];
    float2 uv_3 [[user(UV)]];
    [[flat]] uint index_5 [[user(INDEX)]];
};

[[fragment]] pixelOutput_2 sprite_fragment(pixelInput_2 _S40 [[stage_in]], float4 position_3 [[position]], Target_0 constant* target_3 [[buffer(0)]], Shape_natural_0 device* shapes_3 [[buffer(2)]], Clip_natural_0 device* clips_3 [[buffer(1)]], Gradient_natural_0 device* gradients_3 [[buffer(3)]], Tile_natural_0 device* tiles_3 [[buffer(5)]], packed_float4 device* edges_3 [[buffer(6)]], Sprite_natural_0 device* sprites_3 [[buffer(4)]], sampler nearest_sampler_3 [[sampler(1)]], sampler linear_sampler_3 [[sampler(0)]], texture2d<float, access::sample> image_3 [[texture(8)]], texture2d<float, access::sample> chroma_3 [[texture(9)]], texture2d<float, access::sample> chroma_apart_3 [[texture(10)]])
{
    thread KernelContext_0 kernelContext_7;
    (&kernelContext_7)->target_0 = target_3;
    (&kernelContext_7)->shapes_0 = shapes_3;
    (&kernelContext_7)->clips_0 = clips_3;
    (&kernelContext_7)->gradients_0 = gradients_3;
    (&kernelContext_7)->tiles_0 = tiles_3;
    (&kernelContext_7)->edges_0 = edges_3;
    (&kernelContext_7)->sprites_0 = sprites_3;
    (&kernelContext_7)->nearest_sampler_0 = nearest_sampler_3;
    (&kernelContext_7)->linear_sampler_0 = linear_sampler_3;
    (&kernelContext_7)->image_0 = image_3;
    (&kernelContext_7)->chroma_0 = chroma_3;
    (&kernelContext_7)->chroma_apart_0 = chroma_apart_3;
    thread Sprite_natural_0 _S41 = sprites_3[_S40.index_5];
    thread SpriteVertex_0 _S42;
    (&_S42)->position_2 = position_3;
    (&_S42)->local_3 = _S40.local_4;
    (&_S42)->uv_1 = _S40.uv_3;
    (&_S42)->index_4 = _S40.index_5;
    float _S43 = sprite_coverage_0(&_S41, &_S42, &kernelContext_7);
    float4 _S44 = texel_at_0((&kernelContext_7)->image_0, _S40.uv_3, (&_S41)->level_0, &kernelContext_7);
    thread float4 texel_0 = _S44;
    uint _S45 = (&_S41)->kind_1;
    if(((&_S41)->kind_1) == 3U)
    {
        texel_0.w = 1.0f;
    }
    if(_S45 == 0U)
    {
        texel_0 = float4(texel_0.x) ;
    }
    else
    {
        if(_S45 == 1U)
        {
            texel_0.xyz = texel_0.xyz * float3(texel_0.w) ;
        }
    }
    pixelOutput_2 _S46 = { texel_0 * float4((&_S41)->color_0)  * float4(_S43)  };
    return _S46;
}

float3 rgb_of_0(float y_2, float cb_0, float cr_0, uint kind_2)
{
    uint coefficients_0 = kind_2 & 3U;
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
    float _S47 = red_blue_0.x;
    float _S48 = 1.0f - _S47;
    float r_3 = y_2 + 2.0f * _S48 * cr_0;
    float _S49 = red_blue_0.y;
    float b_0 = y_2 + 2.0f * (1.0f - _S49) * cb_0;
    return saturate(float3(r_3, (y_2 - _S47 * r_3 - _S49 * b_0) / (_S48 - _S49), b_0));
}

struct pixelOutput_3
{
    float4 output_3 [[color(0)]];
};

struct pixelInput_3
{
    float2 local_5 [[user(LOCAL)]];
    float2 uv_4 [[user(UV)]];
    [[flat]] uint index_6 [[user(INDEX)]];
};

[[fragment]] pixelOutput_3 yuv_fragment(pixelInput_3 _S50 [[stage_in]], float4 position_4 [[position]], Target_0 constant* target_4 [[buffer(0)]], Shape_natural_0 device* shapes_4 [[buffer(2)]], Clip_natural_0 device* clips_4 [[buffer(1)]], Gradient_natural_0 device* gradients_4 [[buffer(3)]], Tile_natural_0 device* tiles_4 [[buffer(5)]], packed_float4 device* edges_4 [[buffer(6)]], Sprite_natural_0 device* sprites_4 [[buffer(4)]], sampler nearest_sampler_4 [[sampler(1)]], sampler linear_sampler_4 [[sampler(0)]], texture2d<float, access::sample> image_4 [[texture(8)]], texture2d<float, access::sample> chroma_4 [[texture(9)]], texture2d<float, access::sample> chroma_apart_4 [[texture(10)]])
{
    thread KernelContext_0 kernelContext_8;
    (&kernelContext_8)->target_0 = target_4;
    (&kernelContext_8)->shapes_0 = shapes_4;
    (&kernelContext_8)->clips_0 = clips_4;
    (&kernelContext_8)->gradients_0 = gradients_4;
    (&kernelContext_8)->tiles_0 = tiles_4;
    (&kernelContext_8)->edges_0 = edges_4;
    (&kernelContext_8)->sprites_0 = sprites_4;
    (&kernelContext_8)->nearest_sampler_0 = nearest_sampler_4;
    (&kernelContext_8)->linear_sampler_0 = linear_sampler_4;
    (&kernelContext_8)->image_0 = image_4;
    (&kernelContext_8)->chroma_0 = chroma_4;
    (&kernelContext_8)->chroma_apart_0 = chroma_apart_4;
    thread Sprite_natural_0 _S51 = sprites_4[_S50.index_6];
    thread float2 luma_size_0;
    thread float _S52 = luma_size_0.x;
    thread float _S53 = luma_size_0.y;
    (*((&_S52)) = (image_4).get_width(0)),(*((&_S53)) = (image_4).get_height(0));
    luma_size_0.y = _S53;
    luma_size_0.x = _S52;
    thread float2 chroma_size_0;
    thread float _S54 = chroma_size_0.x;
    thread float _S55 = chroma_size_0.y;
    (*((&_S54)) = (chroma_4).get_width(0)),(*((&_S55)) = (chroma_4).get_height(0));
    chroma_size_0.y = _S55;
    chroma_size_0.x = _S54;
    float2 share_0 = round(luma_size_0 / chroma_size_0);
    thread float2 at_0 = _S50.uv_4 * luma_size_0;
    uint _S56 = (&_S51)->kind_1;
    if((((&_S51)->kind_1) & 64U) != 0U)
    {
        at_0.x = at_0.x + (share_0.x - 1.0f) * 0.5f;
    }
    if((_S56 & 128U) != 0U)
    {
        at_0.y = at_0.y + (share_0.y - 1.0f) * 0.5f;
    }
    float2 chroma_uv_0 = at_0 / (share_0 * chroma_size_0);
    float _S57 = (&_S51)->level_0;
    float chroma_level_0;
    if(((&_S51)->level_0) < 0.0f)
    {
        chroma_level_0 = _S57;
    }
    else
    {
        chroma_level_0 = max(_S57 - log2(min(share_0.x, share_0.y)), 0.0f);
    }
    float4 _S58 = texel_at_0((&kernelContext_8)->image_0, _S50.uv_4, _S57, &kernelContext_8);
    float y_3 = _S58.x;
    float4 _S59 = texel_at_0((&kernelContext_8)->chroma_0, chroma_uv_0, chroma_level_0, &kernelContext_8);
    thread float2 c_0 = _S59.xy;
    if((_S56 & 32U) != 0U)
    {
        float4 _S60 = texel_at_0((&kernelContext_8)->chroma_apart_0, chroma_uv_0, chroma_level_0, &kernelContext_8);
        c_0.y = _S60.x;
    }
    else
    {
        if((_S56 & 16U) != 0U)
        {
            c_0 = c_0.yx;
        }
    }
    bool wide_0 = (_S56 & 8U) != 0U;
    float unit_0;
    if(wide_0)
    {
        unit_0 = 255.99609375f;
    }
    else
    {
        unit_0 = 255.0f;
    }
    float y_4 = y_3 * unit_0;
    c_0 = c_0 * float2(unit_0)  - float2(128.0f) ;
    float y_5;
    if((_S56 & 4U) != 0U)
    {
        if(wide_0)
        {
            y_5 = 255.75f;
        }
        else
        {
            y_5 = 255.0f;
        }
        float y_6 = y_4 / y_5;
        c_0 = c_0 / float2(y_5) ;
        y_5 = y_6;
    }
    else
    {
        float _S61 = (y_4 - 16.0f) / 219.0f;
        c_0 = c_0 / float2(224.0f) ;
        y_5 = _S61;
    }
    thread SpriteVertex_0 _S62;
    (&_S62)->position_2 = position_4;
    (&_S62)->local_3 = _S50.local_5;
    (&_S62)->uv_1 = _S50.uv_4;
    (&_S62)->index_4 = _S50.index_6;
    float _S63 = sprite_coverage_0(&_S51, &_S62, &kernelContext_8);
    pixelOutput_3 _S64 = { float4(rgb_of_0(y_5, c_0.x, c_0.y, _S56), 1.0f) * float4((&_S51)->color_0)  * float4(_S63)  };
    return _S64;
}

struct shape_vertex_Result_0
{
    float4 position_5 [[position]];
    float2 local_6 [[user(LOCAL)]];
    uint index_7 [[user(INDEX)]];
};

struct ShapeVertex_0
{
    float4 position_6;
    float2 local_7;
    [[flat]] uint index_8;
};

[[vertex]] shape_vertex_Result_0 shape_vertex(uint vertex_0 [[vertex_id]], uint instance_0 [[instance_id]], uint base_instance_0 [[base_instance]], Target_0 constant* target_5 [[buffer(0)]], Shape_natural_0 device* shapes_5 [[buffer(2)]], Clip_natural_0 device* clips_5 [[buffer(1)]], Gradient_natural_0 device* gradients_5 [[buffer(3)]], Tile_natural_0 device* tiles_5 [[buffer(5)]], packed_float4 device* edges_5 [[buffer(6)]], Sprite_natural_0 device* sprites_5 [[buffer(4)]], sampler nearest_sampler_5 [[sampler(1)]], sampler linear_sampler_5 [[sampler(0)]], texture2d<float, access::sample> image_5 [[texture(8)]], texture2d<float, access::sample> chroma_5 [[texture(9)]], texture2d<float, access::sample> chroma_apart_5 [[texture(10)]])
{
    thread KernelContext_0 kernelContext_9;
    (&kernelContext_9)->target_0 = target_5;
    (&kernelContext_9)->shapes_0 = shapes_5;
    (&kernelContext_9)->clips_0 = clips_5;
    (&kernelContext_9)->gradients_0 = gradients_5;
    (&kernelContext_9)->tiles_0 = tiles_5;
    (&kernelContext_9)->edges_0 = edges_5;
    (&kernelContext_9)->sprites_0 = sprites_5;
    (&kernelContext_9)->nearest_sampler_0 = nearest_sampler_5;
    (&kernelContext_9)->linear_sampler_0 = linear_sampler_5;
    (&kernelContext_9)->image_0 = image_5;
    (&kernelContext_9)->chroma_0 = chroma_5;
    (&kernelContext_9)->chroma_apart_0 = chroma_apart_5;
    uint index_9 = target_5->first_0 + (instance_0 - base_instance_0);
    float4 _S65 = float4(shapes_5[index_9].rect_0) ;
    float2 local_8 = float2(float(vertex_0 & 1U), float(vertex_0 >> 1U)) * _S65.zw;
    thread ShapeVertex_0 result_0;
    float4 _S66 = on_target_0(_S65.xy + local_8, &kernelContext_9);
    (&result_0)->position_6 = _S66;
    (&result_0)->local_7 = local_8;
    (&result_0)->index_8 = index_9;
    thread shape_vertex_Result_0 _S67;
    (&_S67)->position_5 = result_0.position_6;
    (&_S67)->local_6 = result_0.local_7;
    (&_S67)->index_7 = result_0.index_8;
    return _S67;
}

struct tile_vertex_Result_0
{
    float4 position_7 [[position]];
    float2 local_9 [[user(LOCAL)]];
    uint index_10 [[user(INDEX)]];
};

[[vertex]] tile_vertex_Result_0 tile_vertex(uint vertex_1 [[vertex_id]], uint instance_1 [[instance_id]], uint base_instance_1 [[base_instance]], Target_0 constant* target_6 [[buffer(0)]], Shape_natural_0 device* shapes_6 [[buffer(2)]], Clip_natural_0 device* clips_6 [[buffer(1)]], Gradient_natural_0 device* gradients_6 [[buffer(3)]], Tile_natural_0 device* tiles_6 [[buffer(5)]], packed_float4 device* edges_6 [[buffer(6)]], Sprite_natural_0 device* sprites_6 [[buffer(4)]], sampler nearest_sampler_6 [[sampler(1)]], sampler linear_sampler_6 [[sampler(0)]], texture2d<float, access::sample> image_6 [[texture(8)]], texture2d<float, access::sample> chroma_6 [[texture(9)]], texture2d<float, access::sample> chroma_apart_6 [[texture(10)]])
{
    thread KernelContext_0 kernelContext_10;
    (&kernelContext_10)->target_0 = target_6;
    (&kernelContext_10)->shapes_0 = shapes_6;
    (&kernelContext_10)->clips_0 = clips_6;
    (&kernelContext_10)->gradients_0 = gradients_6;
    (&kernelContext_10)->tiles_0 = tiles_6;
    (&kernelContext_10)->edges_0 = edges_6;
    (&kernelContext_10)->sprites_0 = sprites_6;
    (&kernelContext_10)->nearest_sampler_0 = nearest_sampler_6;
    (&kernelContext_10)->linear_sampler_0 = linear_sampler_6;
    (&kernelContext_10)->image_0 = image_6;
    (&kernelContext_10)->chroma_0 = chroma_6;
    (&kernelContext_10)->chroma_apart_0 = chroma_apart_6;
    uint index_11 = target_6->first_0 + (instance_1 - base_instance_1);
    float4 _S68 = float4(tiles_6[index_11].rect_2) ;
    float2 local_10 = float2(float(vertex_1 & 1U), float(vertex_1 >> 1U)) * _S68.zw;
    thread ShapeVertex_0 result_1;
    float4 _S69 = on_target_0(_S68.xy + local_10, &kernelContext_10);
    (&result_1)->position_6 = _S69;
    (&result_1)->local_7 = local_10;
    (&result_1)->index_8 = index_11;
    thread tile_vertex_Result_0 _S70;
    (&_S70)->position_7 = result_1.position_6;
    (&_S70)->local_9 = result_1.local_7;
    (&_S70)->index_10 = result_1.index_8;
    return _S70;
}

struct sprite_vertex_Result_0
{
    float4 position_8 [[position]];
    float2 local_11 [[user(LOCAL)]];
    float2 uv_5 [[user(UV)]];
    uint index_12 [[user(INDEX)]];
};

[[vertex]] sprite_vertex_Result_0 sprite_vertex(uint vertex_2 [[vertex_id]], uint instance_2 [[instance_id]], uint base_instance_2 [[base_instance]], Target_0 constant* target_7 [[buffer(0)]], Shape_natural_0 device* shapes_7 [[buffer(2)]], Clip_natural_0 device* clips_7 [[buffer(1)]], Gradient_natural_0 device* gradients_7 [[buffer(3)]], Tile_natural_0 device* tiles_7 [[buffer(5)]], packed_float4 device* edges_7 [[buffer(6)]], Sprite_natural_0 device* sprites_7 [[buffer(4)]], sampler nearest_sampler_7 [[sampler(1)]], sampler linear_sampler_7 [[sampler(0)]], texture2d<float, access::sample> image_7 [[texture(8)]], texture2d<float, access::sample> chroma_7 [[texture(9)]], texture2d<float, access::sample> chroma_apart_7 [[texture(10)]])
{
    thread KernelContext_0 kernelContext_11;
    (&kernelContext_11)->target_0 = target_7;
    (&kernelContext_11)->shapes_0 = shapes_7;
    (&kernelContext_11)->clips_0 = clips_7;
    (&kernelContext_11)->gradients_0 = gradients_7;
    (&kernelContext_11)->tiles_0 = tiles_7;
    (&kernelContext_11)->edges_0 = edges_7;
    (&kernelContext_11)->sprites_0 = sprites_7;
    (&kernelContext_11)->nearest_sampler_0 = nearest_sampler_7;
    (&kernelContext_11)->linear_sampler_0 = linear_sampler_7;
    (&kernelContext_11)->image_0 = image_7;
    (&kernelContext_11)->chroma_0 = chroma_7;
    (&kernelContext_11)->chroma_apart_0 = chroma_apart_7;
    uint index_13 = target_7->first_0 + (instance_2 - base_instance_2);
    Sprite_natural_0 s_3 = sprites_7[index_13];
    float2 corner_0 = float2(float(vertex_2 & 1U), float(vertex_2 >> 1U));
    float4 _S71 = float4(s_3.rect_3) ;
    float2 _S72 = _S71.zw;
    float2 half_size_6 = _S72 * float2(0.5f) ;
    float2 _S73 = corner_0 * _S72;
    float2 from_middle_0 = _S73 - half_size_6;
    float cosine_0 = cos(s_3.turn_0);
    float sine_0 = sin(s_3.turn_0);
    float _S74 = from_middle_0.x;
    float _S75 = from_middle_0.y;
    thread SpriteVertex_0 result_2;
    float4 _S76 = on_target_0(_S71.xy + half_size_6 + float2(_S74 * cosine_0 - _S75 * sine_0, _S74 * sine_0 + _S75 * cosine_0), &kernelContext_11);
    (&result_2)->position_2 = _S76;
    (&result_2)->local_3 = _S73;
    float4 _S77 = float4(s_3.uv_0) ;
    (&result_2)->uv_1 = _S77.xy + corner_0 * _S77.zw;
    (&result_2)->index_4 = index_13;
    thread sprite_vertex_Result_0 _S78;
    (&_S78)->position_8 = result_2.position_2;
    (&_S78)->local_11 = result_2.local_3;
    (&_S78)->uv_5 = result_2.uv_1;
    (&_S78)->index_12 = result_2.index_4;
    return _S78;
}

