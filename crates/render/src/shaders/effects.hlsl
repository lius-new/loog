// Passes over whole textures: downsample, blur, composite a layer, blend,
// drop shadow and frosted glass. Keep in step with web/effects.wgsl. All
// colours are premultiplied. Positions are screen pixels.

cbuffer Effect : register(b0) {
    float4 target;     // 1/size of the render target, its screen origin
    float4 dest;       // quad: x, y, w, h
    float4 src0;       // texture 0: screen origin, uv per pixel
    float4 lim0;       // texture 0: uv range holding valid texels
    float4 src1;       // texture 1: screen origin, uv per pixel
    float4 src2;       // mask: screen origin, uv per pixel
    float4 m0, m1, m2; // colour matrix
    float4 t0, t1, t2; // homography applied to the quad
    float4 clip;       // x0, y0, x1, y1
    float4 shape;      // glass outline: centre, half size
    float4 params;     // opacity, blend mode or sigma, radius or has-mask, clip radius
    float4 color;      // shadow colour, glass tint, or blur step
};

Texture2D tex0 : register(t0);
Texture2D tex1 : register(t1);
Texture2D mask : register(t2);
SamplerState smooth : register(s0);

struct Pixel {
    float4 position : SV_Position;
    float2 local : LOCAL; // before the homography
};

Pixel vs(uint id : SV_VertexID) {
    float2 p = dest.xy + float2(id & 1, id >> 1) * dest.zw;
    float3 v = float3(p, 1);
    float3 h = float3(dot(t0.xyz, v), dot(t1.xyz, v), dot(t2.xyz, v));
    Pixel o;
    o.position = float4(
        (h.xy - target.zw * h.z) * target.xy * float2(2, -2) + float2(-1, 1) * h.z, 0, h.z);
    o.local = p;
    return o;
}

float4 first(float2 p) {
    return tex0.SampleLevel(smooth, clamp((p - src0.xy) * src0.zw, lim0.xy, lim0.zw), 0);
}

float4 second(float2 p) {
    return tex1.SampleLevel(smooth, (p - src1.xy) * src1.zw, 0);
}

float sd_round(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - (half_size - radius);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

float inside(float2 screen) {
    float2 half_clip = (clip.zw - clip.xy) * 0.5;
    float r = min(params.w, min(half_clip.x, half_clip.y));
    return saturate(0.5 - sd_round(screen - clip.xy - half_clip, half_clip, r));
}

float4 filtered(float4 c) {
    float4 v = float4(c.rgb / max(c.a, 1e-5), 1);
    return float4(saturate(float3(dot(m0, v), dot(m1, v), dot(m2, v))) * c.a, c.a);
}

float4 ps_copy(Pixel i) : SV_Target {
    return first(i.local);
}

float4 ps_blur(Pixel i) : SV_Target {
    float sigma = params.y;
    int reach = min(int(ceil(3.0 * sigma)), 12);
    float2 uv = (i.local - src0.xy) * src0.zw;
    float4 sum = 0;
    float total = 0;
    [loop] for (int k = -reach; k <= reach; k++) {
        float w = exp(-float(k * k) / (2.0 * sigma * sigma));
        sum += tex0.SampleLevel(smooth, clamp(uv + color.xy * k, lim0.xy, lim0.zw), 0) * w;
        total += w;
    }
    return sum / total;
}

// The layer's texel, masked and filtered, before opacity.
float4 layer_texel(float2 p) {
    float4 c = first(p);
    if (params.z != 0.0) {
        c *= mask.SampleLevel(smooth, (p - src2.xy) * src2.zw, 0).a;
    }
    return filtered(c);
}

float4 ps_layer(Pixel i) : SV_Target {
    return layer_texel(i.local) * (params.x * inside(i.position.xy + target.zw));
}

float3 blend(float3 b, float3 s, int mode) {
    if (mode == 1) return b * s;
    if (mode == 2) return b + s - b * s;
    if (mode == 3) return b <= 0.5 ? 2.0 * b * s : 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
    if (mode == 4) return min(b, s);
    if (mode == 5) return max(b, s);
    if (mode == 6) return abs(b - s);
    if (mode == 7) return min(b + s, 1.0);
    if (mode == 8) {
        float3 d = b <= 0.25 ? ((16.0 * b - 12.0) * b + 4.0) * b : sqrt(b);
        return s <= 0.5 ? b - (1.0 - 2.0 * s) * b * (1.0 - b) : b + (2.0 * s - 1.0) * (d - b);
    }
    if (mode == 9) return b <= 0.0 ? 0.0 : min(1.0, b / max(1.0 - s, 1e-5));
    return s;
}

// Reads a copy of what is below and writes the combined result.
float4 ps_blend(Pixel i) : SV_Target {
    float2 screen = i.position.xy + target.zw;
    float4 s = layer_texel(i.local) * (params.x * inside(screen));
    float4 d = second(screen);
    float3 cs = s.rgb / max(s.a, 1e-5);
    float3 cb = d.rgb / max(d.a, 1e-5);
    float3 mixed = blend(cb, cs, int(params.y));
    float3 rgb = s.rgb * (1.0 - d.a) + s.a * d.a * mixed + d.rgb * (1.0 - s.a);
    return float4(rgb, s.a + d.a * (1.0 - s.a));
}

float4 ps_shadow(Pixel i) : SV_Target {
    return color * (first(i.local).a * params.x * inside(i.position.xy + target.zw));
}

// tex0 is the blurred backdrop, tex1 the untouched one.
float4 ps_glass(Pixel i) : SV_Target {
    float2 screen = i.position.xy + target.zw;
    float4 frosted = filtered(first(screen));
    frosted = color + frosted * (1.0 - color.a);
    float d = sd_round(screen - shape.xy, shape.zw, params.z);
    float cover = saturate(0.5 - d) * params.x * inside(screen);
    return lerp(second(screen), frosted, cover);
}
