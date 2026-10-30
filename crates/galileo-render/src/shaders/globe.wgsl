// Terrain tiles and draped image overlays.
// Positions are relative to a per-draw origin; `mvp` already includes the origin-to-eye offset
// (computed in f64 on the CPU), which keeps full precision at street level.

struct Draw {
    mvp: mat4x4<f32>,
    // xy: offset, z: scale of the tile inside its texture (ancestor fallback)
    rect: vec4<f32>,
    tint: vec4<f32>,
    // x: depth bias factor, y: pixels per point, zw: viewport size in pixels
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> d: Draw;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@location(0) p: vec3<f32>, @location(1) uv: vec2<f32>) -> VOut {
    var o: VOut;
    var c = d.mvp * vec4<f32>(p, 1.0);
    // Reversed-Z: scaling z pulls the surface slightly towards the eye.
    c.z = c.z * (1.0 + d.params.x);
    o.pos = c;
    o.uv = d.rect.xy + uv * d.rect.z;
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, i.uv) * d.tint;
}
