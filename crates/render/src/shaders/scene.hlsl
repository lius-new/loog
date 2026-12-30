// The scene shader: every primitive is a shape (coverage) filled with a paint
// (colour). Output is premultiplied.

cbuffer Target : register(b0) {
    float2 inv_size;
    float2 origin; // screen position of the target's first pixel
    float opaque;  // not zero: text may be smoothed by thirds of a pixel
};
cbuffer Clips : register(b1) {
    float4 clips[1024]; // per clip: rectangle, (radius, fading, 0, 0), then the two fades
};

Texture2D<float> atlas : register(t0);
Texture2D<float4> image : register(t1); // premultiplied
Buffer<float4> data : register(t2);
SamplerState smooth : register(s0);

struct Instance {
    int4 rect : RECT;
    float4 color : COLOR0;
    float4 color2 : COLOR1;
    uint4 params : PARAMS;
    uint2 slots : SLOTS; // data, transform
};

struct Pixel {
    float4 position : SV_Position;
    float2 local : LOCAL;
    nointerpolation float4 color : COLOR0;
    nointerpolation float4 color2 : COLOR1;
    nointerpolation float4 box : BOX; // corner.xy, half size.zw
    nointerpolation uint4 params : PARAMS;
    nointerpolation uint2 slots : SLOTS; // data, transformed
};

Pixel vs(Instance i, uint id : SV_VertexID) {
    float4 r = float4(i.rect) * 0.25;
    float2 corner = float2(id & 1, id >> 1);
    Pixel o;
    float2 p;
    if (i.slots.y == 0) {
        // Clamping the corners clips the quad; `local` follows, so shapes keep
        // their geometry.
        float4 clip = clips[i.params.w * 4];
        p = clamp(r.xy + corner * r.zw, clip.xy, clip.zw);
        o.position = float4((p - origin) * inv_size * float2(2, -2) + float2(-1, 1), 0, 1);
    } else {
        // A pixel of skirt, so that anti-aliasing is not cut off.
        p = r.xy - 1.0 + corner * (r.zw + 2.0);
        float3 v = float3(p, 1);
        float3 h = float3(
            dot(data[i.slots.y].xyz, v), dot(data[i.slots.y + 1].xyz, v), dot(data[i.slots.y + 2].xyz, v));
        o.position = float4(
            (h.xy - origin * h.z) * inv_size * float2(2, -2) + float2(-1, 1) * h.z, 0, h.z);
    }
    o.local = p - r.xy;
    o.color = i.color;
    o.color2 = i.color2;
    o.box = float4(r.xy, r.zw * 0.5);
    o.params = i.params;
    o.slots = uint2(i.slots.x, i.slots.y != 0);
    return o;
}

float sd_round(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - (half_size - radius);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

float coverage(float d, float pixel) {
    return saturate(0.5 - d / pixel);
}

// ---- soft rounded-box shadow (closed form in x, four samples in y) ---------

float2 erf2(float2 x) {
    float2 s = sign(x), a = abs(x);
    float2 t = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    t *= t;
    return s - s / (t * t);
}

float shadow_row(float x, float y, float sigma, float corner, float2 half_size) {
    float delta = min(half_size.y - corner - abs(y), 0.0);
    float curved = half_size.x - corner + sqrt(max(0.0, corner * corner - delta * delta));
    float2 integral = 0.5 + 0.5 * erf2((x + float2(-curved, curved)) * (0.70710678 / sigma));
    return integral.y - integral.x;
}

float box_shadow(float2 p, float2 half_size, float sigma, float corner) {
    if (half_size.x <= 0.0 || half_size.y <= 0.0) {
        return 0.0;
    }
    float low = p.y - half_size.y;
    float high = p.y + half_size.y;
    float start = clamp(-3.0 * sigma, low, high);
    float stop = clamp(3.0 * sigma, low, high);
    float step_y = (stop - start) / 4.0;
    float y = start + step_y * 0.5;
    float value = 0.0;
    for (int k = 0; k < 4; k++) {
        float gauss = exp(-(y * y) / (2.0 * sigma * sigma)) / (2.50662827 * sigma);
        value += shadow_row(p.x, p.y - y, sigma, corner, half_size) * gauss * step_y;
        y += step_y;
    }
    return value;
}

float soft_box(float2 p, float2 half_size, float sigma, float corner) {
    if (sigma < 0.25) {
        return saturate(0.5 - sd_round(p, half_size, corner));
    }
    return box_shadow(p, half_size, sigma, corner);
}

// ---- dashes ----------------------------------------------------------------

// Distance along the outline of a rounded box, clockwise from the top left.
float along(float2 p, float2 half_size, float r) {
    float2 flat_half = half_size - r;
    float top = 2.0 * flat_half.x;
    float side = 2.0 * flat_half.y;
    float arc = 1.57079633 * r;
    float2 beyond = abs(p) - flat_half;
    if (beyond.x > 0.0 && beyond.y > 0.0) {
        if (p.x > 0.0 && p.y < 0.0) {
            return top + r * atan2(beyond.x, beyond.y);
        }
        if (p.x > 0.0) {
            return top + arc + side + r * atan2(beyond.y, beyond.x);
        }
        if (p.y > 0.0) {
            return 2.0 * top + 2.0 * arc + side + r * atan2(beyond.x, beyond.y);
        }
        return 2.0 * top + 3.0 * arc + 2.0 * side + r * atan2(beyond.y, beyond.x);
    }
    if (beyond.x > beyond.y) {
        return p.x > 0.0 ? top + arc + (p.y + flat_half.y)
                         : 2.0 * top + 3.0 * arc + side + (flat_half.y - p.y);
    }
    return p.y < 0.0 ? p.x + flat_half.x : top + 2.0 * arc + side + (flat_half.x - p.x);
}

// ---- paints ----------------------------------------------------------------

// Interpolate premultiplied, so fading to transparent does not darken.
float4 between(float4 a, float4 b, float t) {
    float alpha = lerp(a.a, b.a, t);
    return float4(lerp(a.rgb * a.a, b.rgb * b.a, t) / max(alpha, 1e-4), alpha);
}

// Fixed per pixel position, so partial redraws reproduce it exactly.
float dither(float2 p) {
    return (frac(52.9829189 * frac(dot(p, float2(0.06711056, 0.00583715)))) - 0.5) / 255.0;
}

float4 gradient(uint at, float t, uint count) {
    uint positions = at + 2 + count;
    float previous = data[positions].x;
    float4 color = data[at + 2];
    [loop] for (uint k = 1; k < count; k++) {
        float next = data[positions + k / 4][k % 4];
        float4 stop = data[at + 2 + k];
        if (t <= previous) {
            break;
        }
        color = between(data[at + 1 + k], stop, saturate((t - previous) / max(next - previous, 1e-5)));
        previous = next;
    }
    return color;
}

float grain(float2 cell) {
    uint2 c = uint2(int2(cell));
    uint h = c.x * 1597334677u ^ c.y * 3812015801u;
    h = (h ^ (h >> 16)) * 2246822519u;
    return (h >> 8) / 16777215.0;
}

// How coverage becomes ink: the curve Loog drew its text with, which makes up
// half of what blending in sRGB loses. Light text on dark is thickened, dark
// text on light thinned a little and mid tones hardly change, so the gaps
// between the strokes of small Chinese text stay open.
static const float TEXT_GAMMA = 1.85;
static const float TEXT_CONTRAST = 0.5;

float3 toned(float3 cover, float3 ink) {
    float3 under = 1.0 - ink; // what such text is taken to lie on
    float3 top = pow(saturate(ink), TEXT_GAMMA);
    float3 bottom = pow(saturate(under), TEXT_GAMMA);
    float3 a = saturate(cover);
    a += (1.0 - a) * TEXT_CONTRAST * bottom * a;
    float3 span = ink - under;
    float3 wanted = pow(top * a + bottom * (1.0 - a), 1.0 / TEXT_GAMMA) - under;
    // Ink as bright as what is under it has no curve to undo.
    return abs(span) < 1.0 / 256.0 ? a : saturate(wanted / (abs(span) < 1.0 / 256.0 ? 1.0 : span));
}

// One coverage for all of red, green and blue: they take the ink's brightness.
float weighted(float cover, float3 ink) {
    float3 linear_ink = pow(saturate(ink), TEXT_GAMMA);
    float lum = pow(dot(linear_ink, float3(0.2126, 0.7152, 0.0722)), 1.0 / TEXT_GAMMA);
    return toned(cover, lum).x;
}

// `cover` differs between red, green and blue only for text smoothed by thirds
// of a pixel; `mask` tells the blend how much of each channel is replaced.
struct Output {
    float4 color : SV_Target0;
    float4 mask : SV_Target1;
};

Output output(float4 color, float3 cover) {
    Output o;
    float3 alpha = color.a * cover;
    float mean = dot(alpha, 1.0 / 3.0);
    o.color = float4(color.rgb * alpha, mean);
    o.mask = float4(alpha, mean);
    return o;
}

// How much is left of a pixel near the sides a clip fades out at. Each vector
// is an edge, how far in it fades, the other edge and the same for it.
float ramps(float4 f, float at) {
    float a = f.y > 0.0 ? saturate((at - f.x) / f.y) : 1.0;
    return f.w > 0.0 ? a * saturate((f.z - at) / f.w) : a;
}

float faded(uint clip, float2 screen) {
    return ramps(clips[clip * 4 + 2], screen.y) * ramps(clips[clip * 4 + 3], screen.x);
}

// The three coverages of one pixel of such a glyph.
float3 thirds(float2 corner, float2 local) {
    int2 at = int2(corner) + int2(int(local.x) * 3, int(local.y));
    return float3(atlas.Load(int3(at, 0)), atlas.Load(int3(at + int2(1, 0), 0)), atlas.Load(int3(at + int2(2, 0), 0)));
}

// Rectangles, circles and upright glyphs in one colour are most of any scene:
// they skip everything below, which roughly halves their cost.
Output simple(Pixel i) {
    float2 half_size = i.box.zw;
    float4 color = i.color;
    float3 cover;
    [branch] if (i.params.z == 1) {
        cover = weighted(atlas.Load(int3(int2(float2(i.params.xy) + i.local), 0)), color.rgb);
    } else if (i.params.z == 10) {
        float3 by_third = thirds(float2(i.params.xy), i.local);
        cover = opaque == 0.0 ? (float3)weighted(dot(by_third, 1.0 / 3.0), color.rgb) : toned(by_third, color.rgb);
    } else {
        float radius = min(i.params.x * 0.25, min(half_size.x, half_size.y));
        float d = sd_round(i.local - half_size, half_size, radius);
        cover = saturate(0.5 - d);
        float border = i.params.y * 0.25;
        if (border > 0.0) {
            color = between(i.color2, color, saturate(0.5 - (d + border)));
        }
    }
    float4 clip_radius = clips[i.params.w * 4 + 1];
    if (clip_radius.x > 0.0) {
        float4 clip = clips[i.params.w * 4];
        float2 half_clip = (clip.zw - clip.xy) * 0.5;
        float r = min(clip_radius.x, min(half_clip.x, half_clip.y));
        cover *= saturate(0.5 - sd_round(i.position.xy + origin - clip.xy - half_clip, half_clip, r));
    }
    [branch] if (clip_radius.y != 0.0) {
        cover *= faded(i.params.w, i.position.xy + origin);
    }
    return output(color, cover);
}

Output ps(Pixel i) {
    // Box or glyph (0, 1 or 10), solid paint (high byte 0), no transform.
    [branch] if ((i.params.z < 2 || i.params.z == 10) && i.slots.y == 0) {
        return simple(i);
    }
    uint shape = i.params.z & 0xff;
    uint paint = i.params.z >> 8;
    float2 half_size = i.box.zw;
    float2 p = i.local - half_size;
    // One screen pixel in local units; exactly 1 without a transform.
    float2 dx = ddx(i.local), dy = ddy(i.local);
    float pixel = 1.0;
    if (i.slots.y != 0) {
        pixel = max(length(float2(dx.x, dy.x)), length(float2(dx.y, dy.y)));
        pixel = max(pixel, 1e-4);
    } else {
        dx = float2(1, 0);
        dy = float2(0, 1);
    }

    uint at = i.slots.x; // shape arguments, then paint arguments
    float radius = min(i.params.x * 0.25, min(half_size.x, half_size.y));
    float cover = 1.0;
    float inner = 1.0; // 0 on the border of an outlined box
    float3 lettering = 0.0; // a painted glyph's coverage, toned once its colour is known

    [branch] if (shape == 1) { // glyph
        float2 texel = float2(i.params.xy) + i.local;
        if (i.slots.y == 0) {
            cover = atlas.Load(int3(int2(texel), 0));
        } else {
            cover = atlas.SampleLevel(smooth, texel / 1024.0, 0);
        }
        if (paint == 0) {
            cover = weighted(cover, i.color.rgb);
        } else {
            lettering = cover;
            cover = 1.0;
        }
    } else if (shape == 10) { // the same by thirds
        float2 middle = float2(i.params.xy) + float2(i.local.x * 3.0, i.local.y);
        float3 by_third = 0.0;
        for (int k = -1; k <= 1; k++) {
            float2 texel = middle + float2(k, 0);
            by_third[k + 1] = i.slots.y == 0 ? atlas.Load(int3(int2(texel), 0)) : atlas.SampleLevel(smooth, texel / 1024.0, 0);
        }
        float grey = dot(by_third, 1.0 / 3.0);
        if (paint == 0) {
            cover = weighted(grey, i.color.rgb);
        } else {
            lettering = opaque == 0.0 || i.slots.y != 0 ? (float3)grey : by_third;
            cover = 1.0;
        }
    } else if (shape == 0) { // box
        float d = sd_round(p, half_size, radius);
        cover = coverage(d, pixel);
        float border = i.params.y * 0.25;
        if (border > 0.0) {
            inner = coverage(d + border, pixel);
        }
    } else if (shape == 2) { // segment
        float width = i.params.x * 0.25;
        float2 end = half_size - (width * 0.5 + 1.0);
        float2 a = -end;
        float2 b = end;
        if (i.params.y != 0) {
            a.y = end.y;
            b.y = -end.y;
        }
        float2 pa = p - a;
        float2 ba = b - a;
        float t = saturate(dot(pa, ba) / max(dot(ba, ba), 1e-4));
        cover = coverage(length(pa - ba * t) - width * 0.5, pixel);
    } else if (shape == 3) { // outer shadow
        float sigma = i.params.y * 0.25;
        float2 box = half_size - 3.0 * sigma;
        float corner = min(i.params.x * 0.25, min(box.x, box.y));
        cover = soft_box(p, box, sigma, max(corner, 0.0));
        float4 source = data[at];
        float cut = min(data[at + 1].x, min(source.z, source.w));
        cover *= 1.0 - coverage(sd_round(p - source.xy, source.zw, cut), pixel);
        at += 2;
    } else if (shape == 4) { // inset shadow
        float4 args = data[at];
        float sigma = i.params.y * 0.25;
        float2 hole = half_size - args.z;
        float corner = max(min(radius - args.z, min(hole.x, hole.y)), 0.0);
        cover = coverage(sd_round(p, half_size, radius), pixel);
        cover *= 1.0 - soft_box(p - args.xy, hole, sigma, corner);
        at += 1;
    } else if (shape == 5 || shape == 7) { // ring, dashed ring
        float width = i.params.y * 0.25;
        float d = sd_round(p, half_size, radius);
        cover = coverage(d, pixel) * saturate(0.5 + (d + width) / pixel);
        if (shape == 7) {
            float4 args = data[at];
            at += 1;
            float r = max(radius - width * 0.5, 0.0);
            float2 centre = half_size - width * 0.5;
            float total = 4.0 * (centre.x - r + centre.y - r) + 6.28318531 * r;
            float period = max(args.x + args.y, 1.0);
            // A whole number of dashes, so the pattern closes on itself.
            period = total / max(round(total / period), 1.0);
            float dash = args.x * period / max(args.x + args.y, 1.0);
            float s = along(p, centre, r) - args.z;
            float m = s - period * floor(s / period);
            cover *= saturate(0.5 + max(min(m, dash - m), m - period) / pixel);
        }
    } else if (shape == 6) { // a radius per corner
        float4 radii = data[at];
        float r = p.x < 0.0 ? (p.y < 0.0 ? radii.x : radii.w) : (p.y < 0.0 ? radii.y : radii.z);
        cover = coverage(sd_round(p, half_size, min(r, min(half_size.x, half_size.y))), pixel);
        at += 1;
    } else if (shape == 8) { // polygon
        uint n = uint(data[at].x);
        float4 last = data[at + 1 + (n - 1) / 2];
        float2 previous = (n - 1) % 2 == 0 ? last.xy : last.zw;
        float squared = 1e20;
        float side = 1.0;
        [loop] for (uint k = 0; k < n; k++) {
            float4 pair = data[at + 1 + k / 2];
            float2 v = k % 2 == 0 ? pair.xy : pair.zw;
            float2 e = previous - v;
            float2 w = p - v;
            float2 b = w - e * saturate(dot(w, e) / max(dot(e, e), 1e-6));
            squared = min(squared, dot(b, b));
            bool3 c = bool3(p.y >= v.y, p.y < previous.y, e.x * w.y > e.y * w.x);
            if (all(c) || all(!c)) {
                side = -side;
            }
            previous = v;
        }
        cover = coverage(side * sqrt(squared), pixel);
        at += 1 + (n + 1) / 2;
    } else if (shape == 9) { // wave
        float4 args = data[at];
        at += 1;
        float k = 6.28318531 / args.y;
        float angle = k * i.local.x + args.z;
        float edge = -half_size.y + args.x * (1.0 + sin(angle));
        float slope = args.x * k * cos(angle);
        float d = max((edge - p.y) / sqrt(1.0 + slope * slope), sd_round(p, half_size, 0.0));
        cover = coverage(d, pixel);
    }

    float4 color = i.color;
    float2 screen = i.position.xy + origin;
    [branch] if (paint != 0) {
        float4 area = data[at];
        float4 args = data[at + 1];
        float2 size = area.zw;
        float2 centre = i.box.xy + i.local - (area.xy + size * 0.5);
        if (paint <= 3) {
            float t;
            if (paint == 1) {
                t = dot(centre, args.xy) / max(dot(abs(args.xy), size * 0.5), 1e-4) * 0.5 + 0.5;
            } else if (paint == 2) {
                t = length(centre / max(size * 0.5, 1e-4));
            } else {
                t = frac(atan2(centre.x, -centre.y) / 6.28318531 - args.x);
            }
            t = args.z != 0.0 ? frac(t - args.z) : saturate(t);
            color = gradient(at, t, uint(args.w));
            color.rgb += dither(screen);
        } else if (paint == 4) {
            uint width, height;
            image.GetDimensions(width, height);
            float2 texels = float2(width, height);
            float2 scale = size / texels;
            if (args.x == 0.0) {
                scale = max(scale.x, scale.y); // cover
            } else if (args.x == 1.0) {
                scale = min(scale.x, scale.y); // contain
                float2 half_drawn = texels * scale * 0.5;
                float r = min(i.params.x * 0.25, min(half_drawn.x, half_drawn.y));
                cover *= shape == 0 ? coverage(sd_round(centre, half_drawn, r), pixel)
                                    : coverage(sd_round(centre, half_drawn, 0.0), pixel);
            }
            float2 drawn = texels * scale;
            float4 texel = image.SampleGrad(smooth, centre / drawn + 0.5, dx / drawn, dy / drawn);
            color *= float4(texel.rgb / max(texel.a, 1e-4), texel.a);
        } else {
            float cell = args.x;
            float weight = args.y;
            float2 q = centre + size * 0.5 - args.zw;
            uint kind = uint(data[at + 2].x);
            float m;
            if (kind == 0) {
                float2 f = q - cell * floor(q / cell);
                float2 near = min(f, cell - f);
                m = saturate(weight * 0.5 + 0.5 - min(near.x, near.y));
            } else if (kind == 1) {
                float2 f = q - cell * floor(q / cell) - cell * 0.5;
                m = saturate(weight * 0.5 + 0.5 - length(f));
            } else if (kind == 2) {
                float u = (q.x + q.y) * 0.70710678;
                float f = u - cell * floor(u / cell);
                m = saturate(0.5 + max(min(f, weight - f), f - cell));
            } else if (kind == 3) {
                float2 k = floor(q / cell);
                m = frac((k.x + k.y) * 0.5) * 2.0;
            } else {
                m = grain(floor(q / cell));
            }
            color = between(i.color2, i.color, m);
        }
    }
    if (inner < 1.0) {
        color = between(i.color2, color, inner);
    }

    float4 clip_radius = clips[i.params.w * 4 + 1];
    if (i.slots.y != 0 || clip_radius.x > 0.0) {
        float4 clip = clips[i.params.w * 4];
        float2 half_clip = (clip.zw - clip.xy) * 0.5;
        float r = min(clip_radius.x, min(half_clip.x, half_clip.y));
        cover *= saturate(0.5 - sd_round(screen - clip.xy - half_clip, half_clip, r));
    }
    [branch] if (clip_radius.y != 0.0) {
        cover *= faded(i.params.w, screen);
    }
    // Text in a gradient is as heavy as the same text in one colour.
    [branch] if (paint != 0 && (shape == 1 || shape == 10)) {
        bool by_channel = shape == 10 && opaque != 0.0 && i.slots.y == 0;
        float3 ink = by_channel ? toned(lettering, color.rgb) : (float3)weighted(lettering.x, color.rgb);
        return output(color, ink * cover);
    }
    return output(color, cover);
}
