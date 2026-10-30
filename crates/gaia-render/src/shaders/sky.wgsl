// Background: space, atmospheric limb glow and daytime sky near the ground.

struct Draw {
    // col0: forward, col1: right * tan(fov/2) * aspect, col2: up * tan(fov/2),
    // col3: xyz = earth center relative to the eye, w = earth radius
    m: mat4x4<f32>,
    // x: atmosphere scale height (m)
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
};

@group(0) @binding(0) var<uniform> d: Draw;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VOut {
    var o: VOut;
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    o.pos = vec4<f32>(x, y, 0.0, 1.0);
    o.ndc = vec2<f32>(x, y);
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4<f32> {
    let dir = normalize(d.m[0].xyz + i.ndc.x * d.m[1].xyz + i.ndc.y * d.m[2].xyz);
    let c = d.m[3].xyz;
    let r = d.m[3].w;
    let t = dot(c, dir);
    let closest = length(c - dir * max(t, 0.0));
    if (t > 0.0 && closest < r) {
        // Behind the globe (only visible where tiles are still loading).
        return vec4<f32>(0.04, 0.10, 0.20, 1.0);
    }
    let h = max(closest - r, 0.0);
    let glow = exp(-h / d.a.x);
    let up = -normalize(c);
    let elev = clamp(dot(dir, up), 0.0, 1.0);
    let horizon = vec3<f32>(0.62, 0.78, 0.98);
    let zenith = vec3<f32>(0.18, 0.40, 0.85);
    let sky = mix(horizon, zenith, smoothstep(0.0, 0.6, elev));
    let space = vec3<f32>(0.0, 0.0, 0.012);
    return vec4<f32>(mix(space, sky, glow), 1.0);
}
