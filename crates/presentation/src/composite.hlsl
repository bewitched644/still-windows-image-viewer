// Final STILL presentation pass. GPUI renders photographs, controls and cards
// into the scene texture over transparency. This pass evaluates the photo-pigment
// wall material underneath those pixels, creates the visible window silhouette
// and writes premultiplied alpha into the DirectComposition swap chain.
cbuffer CompositeConstants : register(b0) {
    float4 region_rects[8];
    float4 region_radii[8];
    uint region_count;
    uint hdr_active;
    float hdr_white_scale;
    float hdr_pad;
    float2 hdr_source_size;
    float2 hdr_target_size;
};

Texture2D<float4> t_content : register(t0);
Texture2D<float4> t_hdr : register(t1);
SamplerState s_hdr : register(s0);

// The flowing colour field is a native HLSL port of Paper Shaders'
// MeshGradient (Apache-2.0, commit 6a745ab08e96aadab785e52923bab84d41a5f9fe):
// value-noise grain, organic distortion, vortex rotation, inverse-distance
// colour weights and deterministic sine/cosine colour-spot trajectories.
// See assets/tools/paper-shaders.* for the preserved upstream notice/license.
cbuffer MaterialConstants : register(b1) {
    float4 m_current_colors[10];
    float4 m_previous_colors[10];
    // time, transition, current count, previous count
    float4 m_flow;
    // distortion, swirl, grain mixer, grain overlay
    float4 m_optics;
    // exposure, vignette, layout (surface/rail), glass strength
    float4 m_grade;
    // physical left, top, width, height
    float4 m_viewport;
    // dark reserve RGB, wall saturation in w
    float4 m_absorber;
};

struct CompositeVertexOutput {
    float4 position : SV_Position;
};

CompositeVertexOutput composite_vertex(uint vertex_id : SV_VertexID) {
    // Triangle strip in clip space; SV_Position in the pixel shader is already
    // in target pixels with a top-left origin.
    static const float2 corners[4] = {
        float2(-1.0, 1.0), float2(1.0, 1.0),
        float2(-1.0, -1.0), float2(1.0, -1.0)
    };
    CompositeVertexOutput output;
    output.position = float4(corners[vertex_id], 0.0, 1.0);
    return output;
}

float rounded_rect_coverage(float2 pixel_position, float4 rect, float radius) {
    float2 half_size = (rect.zw - rect.xy) * 0.5;
    radius = min(radius, min(half_size.x, half_size.y));
    float2 center = (rect.xy + rect.zw) * 0.5;
    float2 q = abs(pixel_position - center) - half_size + radius;
    float distance_to_edge = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
    // Pixel centres are at integer + 0.5, giving continuous 0..1 coverage over
    // one physical pixel. No multisampling or GDI region is involved.
    return saturate(0.5 - distance_to_edge);
}

float material_fract(float value) {
    return value - floor(value);
}

float2 material_fract(float2 value) {
    return value - floor(value);
}

float material_hash21(float2 p) {
    p = material_fract(p * float2(0.3183099, 0.3678794)) + 0.1;
    p += dot(p, p + 19.19);
    return material_fract(p.x * p.y);
}

float material_value_noise(float2 st) {
    float2 i = floor(st);
    float2 f = material_fract(st);
    float a = material_hash21(i);
    float b = material_hash21(i + float2(1.0, 0.0));
    float c = material_hash21(i + float2(0.0, 1.0));
    float d = material_hash21(i + float2(1.0, 1.0));
    float2 u = f * f * (3.0 - 2.0 * f);
    float x1 = lerp(a, b, u.x);
    float x2 = lerp(c, d, u.x);
    return lerp(x1, x2, u.y);
}

float2 material_rotate(float2 uv, float theta) {
    float c = cos(theta);
    float s = sin(theta);
    return float2(c * uv.x - s * uv.y, s * uv.x + c * uv.y);
}

float2 material_position(int index, float t) {
    float i = (float)index;
    float a = i * 0.37;
    float b = 0.6 + material_fract(i / 3.0) * 0.9;
    float c = 0.8 + material_fract((i + 1.0) / 4.0);
    return 0.5 + 0.5 * float2(sin(t * b + a), cos(t * c + a * 1.5));
}

// Mirrors packages/shaders/src/shaders/mesh-gradient.ts. `uv` uses the
// upstream bottom-origin object coordinates after its +0.5 centering.
float4 wall_mesh_at(float2 uv, bool previous_palette, float flow_time) {
    const float first_frame_offset = 41.5;
    float t = 0.5 * (flow_time + first_frame_offset);
    float2 grain_uv = uv * 1000.0;

    float mixer_grain = 0.0;
    if (m_optics.z > 0.0) {
        mixer_grain = 0.4 * m_optics.z * (material_value_noise(grain_uv) - 0.5);
    }

    float radius = smoothstep(0.0, 1.0, length(uv - 0.5));
    float center = 1.0 - radius;
    [unroll] for (int warp = 1; warp <= 2; warp++) {
        float fi = (float)warp;
        uv.x += m_optics.x * center / fi
            * sin(t + fi * 0.4 * smoothstep(0.0, 1.0, uv.y))
            * cos(0.2 * t + fi * 2.4 * smoothstep(0.0, 1.0, uv.y));
        uv.y += m_optics.x * center / fi
            * cos(t + fi * 2.0 * smoothstep(0.0, 1.0, uv.x));
    }

    float2 rotated = uv - 0.5;
    rotated = material_rotate(rotated, -3.0 * m_optics.y * radius);
    rotated += 0.5;

    float3 color = 0.0;
    float total_weight = 0.0;
    float cool_weight = 0.0;
    float warm_weight = 0.0;
    int count = previous_palette ? (int)m_flow.w : (int)m_flow.z;
    [loop] for (int index = 0; index < 10; index++) {
        if (index >= count) {
            break;
        }
        float4 sampled = previous_palette
            ? m_previous_colors[index]
            : m_current_colors[index];
        float2 position = material_position(index, t) + mixer_grain;
        float distance_to_spot = length(rotated - position);
        distance_to_spot = pow(distance_to_spot, 3.5);
        float weight = 1.0 / (distance_to_spot + 1e-3);
        float active_weight = sampled.a * weight;
        color += sampled.rgb * active_weight;
        total_weight += active_weight;
        if (sampled.a > 0.0) {
            if (index >= 1 && index <= 3) {
                cool_weight += active_weight;
            } else {
                warm_weight += active_weight;
            }
        }
    }
    color /= max(1e-4, total_weight);

    if (m_optics.w > 0.0) {
        float grain = material_value_noise(material_rotate(grain_uv, 1.0) + float2(3.0, 3.0));
        grain = lerp(
            grain,
            material_value_noise(material_rotate(grain_uv, 2.0) + float2(-1.0, -1.0)),
            0.5
        );
        grain = pow(grain, 1.3);
        float grain_v = grain * 2.0 - 1.0;
        float3 grain_color = (float3)step(0.0, grain_v);
        float strength = (m_optics.w <= 1.0 ? m_optics.w : sqrt(m_optics.w)) * abs(grain_v);
        strength = pow(strength, 0.8);
        color = lerp(color, grain_color, min(1.0, 0.35 * strength));
    }
    float family_dominance = max(cool_weight, warm_weight) / max(1e-4, total_weight);
    return float4(color, family_dominance);
}

float4 wall_mesh(float2 uv, bool previous_palette) {
    return wall_mesh_at(uv, previous_palette, m_flow.x);
}

float3 shade_wall_field(float3 color, float dominance, float2 window_uv, float3 absorber) {
    // High-contrast pigment families own the visible colour pools. The dark
    // reserve between them carries a small amount of the photo's most frequent
    // colour, so it remains black-led without becoming a flat pure-black hole.
    float2 centered = window_uv - 0.5;
    float radial = length(centered * float2(1.02, 0.96));
    float edge = smoothstep(0.30, 0.80, radial);
    float visible_family = smoothstep(0.94, 0.9998, dominance);
    float black_field = 1.0 - visible_family;
    float rim = (1.0 - m_grade.y * edge) * m_grade.x;
    color = max(color * visible_family, 0.0) * rim + absorber * black_field;
    return color;
}

float3 grade_wall_saturation(float3 color) {
    float luma = dot(color, float3(0.2126, 0.7152, 0.0722));
    return max(lerp(float3(luma, luma, luma), color, m_absorber.w), 0.0);
}

float glass_gaussian(float value, float center, float width) {
    float offset = (value - center) / width;
    return exp(-offset * offset);
}

// Glassloom's lens finish, kept deliberately light for STILL's dark wall:
// bend the field inward near the edge, brighten the face in its own hue,
// add a narrow directional crest and halo, and shade the lower lip. These are
// optical terms only; they never replace or blur the pigment graphics below.
float3 glass_finish(float3 color, float2 window_uv, bool rail) {
    float2 uv = window_uv;
    float3 glass = color;
    float3 glint_tint = m_grade.z > 1.5
        ? float3(1.0, 1.0, 1.0)
        : float3(0.92, 0.96, 0.985);
    float strength = max(m_grade.w, 0.0);
    if (strength <= 0.0001) {
        return saturate(color);
    }
    if (rail) {
        float left_shoulder = glass_gaussian(uv.x, 0.075, 0.070);
        float right_shoulder = 0.72 * glass_gaussian(uv.x, 0.925, 0.078);
        float shoulders = left_shoulder + right_shoulder;
        float crest = glass_gaussian(uv.y, 0.062, 0.072) * shoulders;
        float halo = glass_gaussian(uv.y, 0.075, 0.205) * (0.30 + 0.70 * saturate(shoulders));
        float sweep_x = 0.705 - 0.255 * uv.y + 0.028 * sin(6.2831853 * uv.y + 0.45);
        float sweep = glass_gaussian(uv.x, sweep_x, 0.072);
        float lower_shade = glass_gaussian(uv.y, 1.0, 0.105);
        glass *= 1.0 + strength * (0.105 * halo + 0.085 * crest + 0.095 * sweep);
        glass += glint_tint
            * (strength * (0.060 * crest + 0.016 * halo + 0.030 * sweep));
        glass *= 1.0 - strength * 0.055 * lower_shade;
        return saturate(glass);
    }

    float left_shoulder = glass_gaussian(uv.x, 0.075, 0.095);
    float right_shoulder = 0.68 * glass_gaussian(uv.x, 0.925, 0.110);
    float shoulders = left_shoulder + right_shoulder;
    float shoulder_depth = 0.013 + 0.055 * pow(abs(2.0 * uv.x - 1.0), 8.0);
    float crest = glass_gaussian(uv.y, shoulder_depth, 0.018) * shoulders;
    float halo = glass_gaussian(uv.y, 0.045, 0.112) * (0.34 + 0.66 * saturate(shoulders));
    float sweep_x = 0.765 - 0.265 * uv.y + 0.035 * sin(6.2831853 * uv.y + 0.65);
    float sweep = glass_gaussian(uv.x, sweep_x, 0.112);
    float lower_shade = glass_gaussian(uv.y, 1.0, 0.080);
    glass *= 1.0 + strength * (0.105 * halo + 0.075 * crest + 0.070 * sweep);
    glass += glint_tint
        * (strength * (0.050 * crest + 0.015 * halo + 0.022 * sweep));
    glass *= 1.0 - strength * 0.040 * lower_shade;
    return saturate(glass);
}

// Settings use the same optical finish, grain controls and brightness as the
// gallery material, but never consume photo pigments, saturation, trajectories
// or the ambient ticker. The texture is a fixed neutral greyscale ink field.
float3 settings_material(float2 window_uv, float2 target_size) {
    float glass_strength = max(m_grade.w, 0.0);
    float2 sample_uv = window_uv;
    float top_bend = pow(saturate(1.0 - window_uv.y / 0.105), 2.0);
    float bottom_bend = pow(saturate(1.0 - (1.0 - window_uv.y) / 0.105), 2.0);
    float left_bend = pow(saturate(1.0 - window_uv.x / 0.085), 2.0);
    float right_bend = pow(saturate(1.0 - (1.0 - window_uv.x) / 0.085), 2.0);
    sample_uv.y += glass_strength * (0.018 * top_bend - 0.018 * bottom_bend);
    sample_uv.x += glass_strength * (0.016 * left_bend - 0.016 * right_bend);
    sample_uv = saturate(sample_uv);

    float aspect = target_size.x / max(target_size.y, 1.0);
    float2 broad_uv = sample_uv * float2(aspect * 1.9, 2.8) + float2(2.7, 5.1);
    float2 mid_uv = sample_uv * float2(aspect * 4.6, 6.4) + float2(-3.2, 1.4);
    float broad = material_value_noise(broad_uv);
    float middle = material_value_noise(mid_uv);
    float ink = 0.070 + 0.046 * broad + 0.022 * middle;

    // Fine and middle grain follow the same tuned mixer/overlay strengths.
    float2 pixel = sample_uv * target_size;
    float fine = material_value_noise(pixel / 2.35 + float2(11.3, 7.9));
    float middle_grain = material_value_noise(pixel / 5.8 + float2(-4.7, 13.1));
    ink += m_optics.w * 0.82 * (fine - 0.5);
    ink += m_optics.z * 0.46 * (middle_grain - 0.5);
    ink = max(ink, 0.0) * m_grade.x;

    float3 color = float3(ink, ink, ink);
    return glass_finish(color, window_uv, false);
}

// Minimal mode is an optical ribbon, not a vertically squashed wall. It keeps
// Paper's organic inverse-distance field and projects the full vertical travel
// into the rail: each column selects the clearest colour family across the
// same Paper mesh that exhibition displays. Pigment islands therefore keep
// their native distortion, swirl, grain and black competition, remain visible
// throughout the trajectory, and flow laterally as their spots move. No
// analytic ellipse or stretched full-wall image is involved.
float3 rail_projection(
    float2 window_uv,
    float object_x,
    float phase,
    float flow_time,
    float pigment_peak
) {
    float3 best_color = 0.0;
    float best_peak = 0.0;
    [unroll] for (int sample = 0; sample <= 8; sample++) {
        float object_y = saturate((float)sample / 8.0 + phase);
        float2 object_uv = float2(object_x, object_y);
        float4 field = wall_mesh_at(object_uv, false, flow_time);
        float3 color = field.rgb;
        if (m_flow.w > 0.5) {
            float4 previous = wall_mesh_at(object_uv, true, flow_time);
            color = lerp(previous.rgb, color, saturate(m_flow.y));
        }
        color = shade_wall_field(color, field.a, window_uv, 0.0);
        float peak = max(color.r, max(color.g, color.b));
        if (peak > best_peak) {
            best_peak = peak;
            best_color = color;
        }
    }
    // A palette-normalised optical threshold lets weaker tails sink into the
    // rail's black reserve. It preserves broad gallery colour islands instead
    // of filling every column merely because one vertical sample was active.
    best_color *= 0.88 * smoothstep(0.66, 0.96, best_peak / pigment_peak);
    return best_color;
}

float3 rail_material(float2 window_uv, float flow_time) {
    // Bend the optical lookup slightly inward near the rounded end lips.
    float left_bend = pow(saturate(1.0 - window_uv.x / 0.085), 2.0);
    float right_bend = pow(saturate(1.0 - (1.0 - window_uv.x) / 0.085), 2.0);
    float glass_strength = max(m_grade.w, 0.0);
    float sample_x = window_uv.x
        + glass_strength * (0.020 * left_bend - 0.020 * right_bend);
    float object_x = (sample_x - 0.5) * 2.4 + 0.5;
    // A small phase slant through the thickness gives the projected ribbon a
    // glassy diagonal flow rather than repeating one identical vertical line.
    float phase = (window_uv.y - 0.5) * 0.055;
    float pigment_peak = 0.0001;
    [unroll] for (int pigment = 0; pigment < 10; pigment++) {
        if (pigment < (int)m_flow.z) {
            float4 current = m_current_colors[pigment];
            pigment_peak = max(pigment_peak, max(current.r, max(current.g, current.b)) * current.a);
        }
        if (pigment < (int)m_flow.w) {
            float4 previous = m_previous_colors[pigment];
            pigment_peak = max(pigment_peak, max(previous.r, max(previous.g, previous.b)) * previous.a);
        }
    }
    float3 nearest = rail_projection(window_uv, object_x, phase, flow_time, pigment_peak);
    // A second phase 1.5 seconds ahead keeps a coloured island in the lens
    // even when the first trajectory pair is between coloured families.
    float3 distant = rail_projection(window_uv, object_x, phase, flow_time + 1.5, pigment_peak);
    float3 color = max(nearest.r, max(nearest.g, nearest.b)) >= max(distant.r, max(distant.g, distant.b))
        ? nearest : distant;
    // The small dominant-colour reserve belongs to the exhibition wall; the
    // rail keeps the family competition's original pure-black separation.
    color = grade_wall_saturation(color);
    return glass_finish(color, window_uv, true);
}

float3 wall_material(float2 pixel, float2 target_size) {
    float2 window_uv = (pixel - m_viewport.xy) / m_viewport.zw;
    window_uv = saturate(window_uv);
    if (m_grade.z > 1.5) {
        return saturate(settings_material(window_uv, target_size));
    }
    if (m_grade.z > 0.5) {
        return saturate(rail_material(window_uv, m_flow.x));
    }
    // The exhibition wall is a shallow glass lens as well. Bend only the
    // material lookup near its outer rim, toward the interior; foreground
    // photos, cards and controls remain pixel-exact GPUI content above it.
    float2 sample_uv = window_uv;
    float top_bend = pow(saturate(1.0 - window_uv.y / 0.105), 2.0);
    float bottom_bend = pow(saturate(1.0 - (1.0 - window_uv.y) / 0.105), 2.0);
    float left_bend = pow(saturate(1.0 - window_uv.x / 0.085), 2.0);
    float right_bend = pow(saturate(1.0 - (1.0 - window_uv.x) / 0.085), 2.0);
    float glass_strength = max(m_grade.w, 0.0);
    sample_uv.y += glass_strength * (0.018 * top_bend - 0.018 * bottom_bend);
    sample_uv.x += glass_strength * (0.016 * left_bend - 0.016 * right_bend);
    sample_uv = saturate(sample_uv);

    // Paper's default object sizing places a square field in the short
    // dimension. STILL caps the long-axis extension so an attached rail stays
    // a readable colour ribbon rather than sampling far outside that square.
    float short_side = max(min(target_size.x, target_size.y), 1.0);
    float ratio = min(max(target_size.x, target_size.y) / short_side, 2.4);
    float2 object_uv;
    if (target_size.x >= target_size.y) {
        object_uv = float2((sample_uv.x - 0.5) * ratio, 0.5 - sample_uv.y);
    } else {
        object_uv = float2(sample_uv.x - 0.5, (0.5 - sample_uv.y) * ratio);
    }
    object_uv += 0.5;

    float4 field = wall_mesh(object_uv, false);
    float3 color = field.rgb;
    if (m_flow.w > 0.5) {
        float4 previous = wall_mesh(object_uv, true);
        color = lerp(previous.rgb, color, saturate(m_flow.y));
    }

    color = shade_wall_field(color, field.a, window_uv, m_absorber.rgb);
    color = grade_wall_saturation(color);
    return glass_finish(color, window_uv, false);
}

float4 composite_fragment(CompositeVertexOutput input) : SV_Target {
    float coverage = region_count == 0 ? 1.0 : 0.0;
    if (region_count > 0) {
        [unroll] for (uint index = 0; index < 8; index++) {
            if (index < region_count) {
                coverage = max(
                    coverage,
                    rounded_rect_coverage(input.position.xy, region_rects[index], region_radii[index].x)
                );
            }
        }
    }

    if (hdr_active != 0) {
        float2 target = hdr_target_size;
        float2 source = hdr_source_size;
        float fit = min(target.x / source.x, target.y / source.y);
        float2 shown = source * fit;
        float2 origin = (target - shown) * 0.5;
        float3 rgb = float3(0.0, 0.0, 0.0);
        if (all(input.position.xy >= origin) && all(input.position.xy < origin + shown)) {
            float2 uv = (input.position.xy - origin) / shown;
            rgb = t_hdr.SampleLevel(s_hdr, uv, 0).rgb * hdr_white_scale;
        }
        return float4(rgb * coverage, coverage);
    }
    float4 content = t_content.Load(int3(int2(input.position.xy), 0));
    float3 rgb = content.rgb;
    if (m_flow.z > 0.5) {
        // GPUI blends straight-alpha primitives over a transparent off-screen
        // target, so `content.rgb` is premultiplied. Put the opaque flowing
        // material underneath; opaque photographs and cards ignore it exactly.
        float2 target_size = m_viewport.zw;
        float3 material = wall_material(input.position.xy, target_size);
        rgb += material * (1.0 - saturate(content.a));
    }
    return float4(saturate(rgb) * coverage, coverage);
}
