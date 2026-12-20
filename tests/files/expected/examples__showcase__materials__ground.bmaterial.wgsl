@group(2) @binding(6) var<uniform> material_values: array<vec4<f32>, 64>;
fn surface(s: SurfaceIn) -> Surface {
    let n2_uv = vec3<f32>(s.uv, 0.0);
    let n3_result = (n2_uv * vec3<f32>(material_values[1].x));
    let n4_sample = textureSample(t0, material_sampler, (n3_result).xy);
    let n4_color = n4_sample.rgb;
    let n4_alpha = n4_sample.a;
    let n5_result = mix(material_values[0].xyz, n4_color, n4_alpha);
    return Surface(n5_result, 0.0f, material_values[2].x, vec3<f32>(0.0f, 0.0f, 0.0f), 1.0f, s.normal, 1.0);
}
const EACH_LIGHT: bool = false;
fn bl_each_light(s: SurfaceIn, light: LightIn) -> vec3<f32> {
    return vec3<f32>(0.0);
}
const BENT_NORMAL: bool = false;
fn bl_surface_normal(s: SurfaceIn) -> vec3<f32> {
    return s.normal;
}
const USES_LIGHTS: bool = false;
const CUSTOM_LIGHTING: bool = false;
const READS_AMBIENT: bool = false;
const MODEL_UV: bool = false;
const OUTLINE: vec4<f32> = vec4<f32>(vec3<f32>(0.0f, 0.0f, 0.0f), 0.0f);
