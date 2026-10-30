// Vector overlays: filled polygons and screen-space-width polylines.

struct Draw {
    mvp: mat4x4<f32>,
    rect: vec4<f32>,
    tint: vec4<f32>,
    // x: depth bias factor, y: pixels per point, zw: viewport size in pixels
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> d: Draw;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_poly(@location(0) p: vec3<f32>, @location(1) color: vec4<f32>) -> VOut {
    var o: VOut;
    var c = d.mvp * vec4<f32>(p, 1.0);
    c.z = c.z * (1.0 + d.params.x);
    o.pos = c;
    o.color = color * d.tint;
    return o;
}

// Each segment is 6 vertices; `sw.x` is the side (+1/-1), `sw.y` the width in points.
@vertex
fn vs_line(
    @location(0) p: vec3<f32>,
    @location(1) q: vec3<f32>,
    @location(2) sw: vec2<f32>,
    @location(3) color: vec4<f32>,
) -> VOut {
    var o: VOut;
    var a = d.mvp * vec4<f32>(p, 1.0);
    var b = d.mvp * vec4<f32>(q, 1.0);
    let eps = 1e-5;
    if (a.w > eps && b.w < eps) {
        // Clip the other endpoint to just in front of the eye so the direction stays valid.
        let t = (a.w - eps) / (a.w - b.w);
        b = mix(a, b, t);
    }
    let vp = d.params.zw;
    let sa = a.xy / a.w * vp * 0.5;
    let sb = b.xy / b.w * vp * 0.5;
    var dir = sb - sa;
    if (length(dir) < 1e-6) {
        dir = vec2<f32>(1.0, 0.0);
    }
    dir = normalize(dir);
    let n = vec2<f32>(-dir.y, dir.x);
    let off = n * (sw.x * max(sw.y * d.params.y, 1.0) * 0.5);
    a.x = a.x + off.x * 2.0 / vp.x * a.w;
    a.y = a.y + off.y * 2.0 / vp.y * a.w;
    a.z = a.z * (1.0 + d.params.x);
    o.pos = a;
    o.color = color * d.tint;
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
    return i.color;
}
