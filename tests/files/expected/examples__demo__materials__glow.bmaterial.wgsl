@group(2) @binding(6) var<uniform> material_values: array<vec4<f32>, 64>;
fn surface(s: SurfaceIn) -> Surface {
    let n2_color = s.color.rgb;
    let n3_factor = pow(1.0 - clamp(dot(s.normal, s.view), 0.0, 1.0), max(material_values[1].x, 0.0));
    let n8_result = (vec3<f32>(n3_factor) * n2_color);
    let n4_seconds = s.time;
    let n5_result = (n4_seconds * material_values[4].x);
    let n6_result = sin(n5_result);
    let n7_result = mix(material_values[2].x, material_values[3].x, n6_result);
    let n9_result = (n8_result * vec3<f32>(n7_result));
    return Surface(n2_color, 0.0f, material_values[0].x, n9_result, 1.0f, s.normal, 1.0);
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
