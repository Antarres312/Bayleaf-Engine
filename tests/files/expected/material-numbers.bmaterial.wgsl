@group(2) @binding(6) var<uniform> material_values: array<vec4<f32>, 64>;
fn surface(s: SurfaceIn) -> Surface {
    let n10_value = material_values[1].x;
    let n7_value = material_values[2].x;
    let n8_value = material_values[3].x;
    let n9_result = (n7_value + n8_value);
    let n2_vector = vec3<f32>(material_values[4].x, material_values[5].x, material_values[6].x);
    let n3_vector = vec3<f32>(material_values[7].x, material_values[8].x, material_values[9].x);
    let n5_result = (n2_vector + n3_vector);
    let n4_vector = vec3<f32>(material_values[10].x, material_values[11].x, material_values[12].x);
    let n6_result = (n5_result + n4_vector);
    let n11_vector = vec3<f32>(material_values[13].x, material_values[14].x, material_values[15].x);
    let n12_result = (n6_result - n11_vector);
    return Surface(material_values[0].xyz, n10_value, n9_result, n12_result, 1.0f, s.normal, 1.0);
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
