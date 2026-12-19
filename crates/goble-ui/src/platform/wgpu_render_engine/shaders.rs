pub(super) const RECT_SHADER: &str = r#"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) size: vec2<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) stroke_color: vec4<f32>,
    @location(4) @interpolate(flat) radius: f32,
    @location(5) @interpolate(flat) stroke_width: f32,
    @location(6) @interpolate(flat) is_stroke: u32,
    @location(7) @interpolate(flat) gradient: u32,
    @location(8) @interpolate(flat) solid_radius: f32,
};

@group(0) @binding(0)
var<uniform> viewport: vec2<f32>;

@vertex
fn vs_main(
    @builtin(vertex_index) vertex_index: u32,
    @location(0) origin: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) stroke_color: vec4<f32>,
    @location(4) radius: f32,
    @location(5) stroke_width: f32,
    @location(6) is_stroke: u32,
    @location(7) gradient: u32,
    @location(8) solid_radius: f32,
) -> VertexOutput {
    let corners = array<vec2<f32>, 4>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0)
    );
    let p = corners[vertex_index];
    let world = origin + p * size;

    var out: VertexOutput;
    out.position = vec4<f32>(
        world / viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0),
        0.0,
        1.0
    );
    out.local = p * size;
    out.size = size;
    out.color = color;
    out.stroke_color = stroke_color;
    out.radius = radius;
    out.stroke_width = stroke_width;
    out.is_stroke = is_stroke;
    out.gradient = gradient;
    out.solid_radius = solid_radius;
    return out;
}

// The one edge-fade curve every fade in the app uses: the CSV/markdown table
// side fades and the chat transcript/composer fades. A logistic CDF normalised
// over [0, 1] is a Gaussian-like S-curve: flat, fully opaque at the solid edge,
// flat, fully transparent at the content edge, with no visible start/stop line
// in the middle. It replaces the old flat linear ramp so a fade reads as a
// soft dissolve rather than a hard-edged wash.
fn edge_fade_alpha(t: f32) -> f32 {
    let x = clamp(t, 0.0, 1.0);
    let k = 10.0;
    let c0 = 1.0 / (1.0 + exp(k * 0.5));
    let c1 = 1.0 / (1.0 + exp(-k * 0.5));
    let c = 1.0 / (1.0 + exp(-k * (x - 0.5)));
    return 1.0 - (c - c0) / (c1 - c0);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let r = clamp(in.radius, 0.0, min(in.size.x, in.size.y) * 0.5);
    let half_size = in.size * 0.5;
    let q = abs(in.local - half_size) - half_size + vec2<f32>(r);
    var dist = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;

    let softness = 0.7;
    if in.is_stroke != 0u {
        let inner = dist + in.stroke_width;
        let stroke_alpha = (1.0 - smoothstep(0.0, softness, dist)) * smoothstep(0.0, softness, inner);
        return vec4<f32>(in.stroke_color.rgb, in.stroke_color.a * stroke_alpha);
    } else {
        let alpha = 1.0 - smoothstep(0.0, softness, dist);
        var a = in.color.a * alpha;
        if in.gradient == 5u {
            // Radial dissolve: opaque through `solid_radius`, then the shared
            // edge curve fades to transparent at half the shorter side (a circle
            // for a square rect). `solid_radius` lets the caller match an
            // overlay circle so the fade starts at the circle's edge.
            let outer = max(min(in.size.x, in.size.y) * 0.5, 0.001);
            let solid = clamp(in.solid_radius, 0.0, outer);
            let d = length(in.local - in.size * 0.5);
            let t = clamp((d - solid) / max(outer - solid, 0.001), 0.0, 1.0);
            a *= edge_fade_alpha(t);
        } else if in.gradient != 0u {
            // Horizontal fades ramp along x, vertical fades along y. Every
            // direction shares `edge_fade_alpha`.
            var t = clamp(in.local.x / max(in.size.x, 0.001), 0.0, 1.0);
            if in.gradient == 3u || in.gradient == 4u {
                t = clamp(in.local.y / max(in.size.y, 0.001), 0.0, 1.0);
            }
            if in.gradient == 1u || in.gradient == 4u {
                // Fade right / fade bottom: transparent at the leading edge,
                // fully opaque at the named edge.
                a *= 1.0 - edge_fade_alpha(t);
            } else {
                // Fade left / fade top: opaque at the named edge, transparent
                // towards the content.
                a *= edge_fade_alpha(t);
            }
        }
        return vec4<f32>(in.color.rgb, a);
    }
}
"#;

pub(super) const TEXT_SHADER: &str = r#"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> viewport: vec2<f32>;

@group(0) @binding(1)
var atlas_texture: texture_2d<f32>;

@group(0) @binding(2)
var atlas_sampler: sampler;

@vertex
fn vs_text(
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> VertexOutput {
    var out: VertexOutput;
    out.position = vec4<f32>(
        position / viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0),
        0.0,
        1.0
    );
    out.uv = uv;
    out.color = color;
    return out;
}

@fragment
fn fs_text(in: VertexOutput) -> @location(0) vec4<f32> {
    let alpha = textureSample(atlas_texture, atlas_sampler, in.uv).r;
    return vec4<f32>(in.color.rgb, in.color.a * alpha);
}
"#;

pub(super) const IMAGE_SHADER: &str = r#"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> viewport: vec2<f32>;

@group(0) @binding(1)
var image_texture: texture_2d<f32>;

@group(0) @binding(2)
var image_sampler: sampler;

@vertex
fn vs_image(
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> VertexOutput {
    var out: VertexOutput;
    out.position = vec4<f32>(
        position / viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0),
        0.0,
        1.0
    );
    out.uv = uv;
    return out;
}

@fragment
fn fs_image(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(image_texture, image_sampler, in.uv);
}
"#;
