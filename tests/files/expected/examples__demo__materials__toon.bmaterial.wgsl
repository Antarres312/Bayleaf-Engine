@group(2) @binding(6) var<uniform> material_values: array<vec4<f32>, 64>;
fn surface(s: SurfaceIn) -> Surface {
    let n9_color = s.color.rgb;
    let n25_color = s.ambient;
    let n3_normal = s.normal;
    let n2_direction = s.light_dir;
    let n4_result = dot(n3_normal, n2_direction);
    let n5_result = (material_values[2].x + (n4_result - material_values[0].x) / select(material_values[1].x - material_values[0].x, 1e-6, abs(material_values[1].x - material_values[0].x) < 1e-6) * (material_values[3].x - material_values[2].x));
    let n7_result = clamp(floor(n5_result * max(floor(material_values[4].x), 2.0)) / (max(floor(material_values[4].x), 2.0) - 1.0), 0.0, 1.0);
    let n2_shadow = s.light_shadow;
    let n6_result = (n7_result * n2_shadow);
    let n26_result = mix(n25_color, vec3<f32>(1.0f), n6_result);
    let n10_result = (n9_color * n26_result);
    let n11_color = s.each_light;
    let n12_result = (n11_color * vec3<f32>(material_values[5].x));
    let n13_result = (n12_result * n9_color);
    let n14_result = (n10_result + n13_result);
    return Surface(vec3<f32>(0.0), 0.0, 1.0, n14_result, 1.0f, s.normal, 1.0);
}
const EACH_LIGHT: bool = true;
fn bl_each_light(s: SurfaceIn, light: LightIn) -> vec3<f32> {
    let n17_color = light.color;
    let n17_falloff = light.falloff;
    let n23_result = (n17_color * vec3<f32>(n17_falloff));
    let n17_nDotL = light.n_dot_l;
    let n18_result = clamp(n17_nDotL, 0.0, 1.0);
    let n17_shadow = light.shadow;
    let n19_result = (n18_result * n17_shadow);
    let n20_result = clamp(floor(n19_result * max(floor(material_values[6].x), 2.0)) / (max(floor(material_values[6].x), 2.0) - 1.0), 0.0, 1.0);
    let n17_main = light.main;
    let n21_result = (1.0 - n17_main);
    let n22_result = (n20_result * n21_result);
    let n24_result = (n23_result * vec3<f32>(n22_result));
    return n24_result;
}
const BENT_NORMAL: bool = false;
fn bl_surface_normal(s: SurfaceIn) -> vec3<f32> {
    return s.normal;
}
const USES_LIGHTS: bool = true;
const CUSTOM_LIGHTING: bool = true;
const READS_AMBIENT: bool = true;
const MODEL_UV: bool = false;
const OUTLINE: vec4<f32> = vec4<f32>(vec3<f32>(0.04f, 0.03f, 0.06f), 0.04f);
