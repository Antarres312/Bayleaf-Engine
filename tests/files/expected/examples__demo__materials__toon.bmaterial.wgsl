@group(2) @binding(6) var<uniform> material_values: array<vec4<f32>, 64>;
fn surface(s: SurfaceIn) -> Surface {
    let n9_color = s.color.rgb;
    let n3_normal = s.normal;
    let n2_direction = s.light_dir;
    let n4_result = dot(n3_normal, n2_direction);
    let n5_result = (material_values[2].x + (n4_result - material_values[0].x) / select(material_values[1].x - material_values[0].x, 1e-6, abs(material_values[1].x - material_values[0].x) < 1e-6) * (material_values[3].x - material_values[2].x));
    let n7_result = clamp(floor(n5_result * max(floor(material_values[4].x), 2.0)) / (max(floor(material_values[4].x), 2.0) - 1.0), 0.0, 1.0);
    let n8_result = (material_values[7].x + (n7_result - material_values[5].x) / select(material_values[6].x - material_values[5].x, 1e-6, abs(material_values[6].x - material_values[5].x) < 1e-6) * (material_values[8].x - material_values[7].x));
    let n2_shadow = s.light_shadow;
    let n15_result = (material_values[11].x + (n2_shadow - material_values[9].x) / select(material_values[10].x - material_values[9].x, 1e-6, abs(material_values[10].x - material_values[9].x) < 1e-6) * (material_values[12].x - material_values[11].x));
    let n6_result = (n8_result * n15_result);
    let n10_result = (n9_color * vec3<f32>(n6_result));
    let n11_color = s.each_light;
    let n12_result = (n11_color * vec3<f32>(material_values[13].x));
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
    let n20_result = clamp(floor(n19_result * max(floor(material_values[14].x), 2.0)) / (max(floor(material_values[14].x), 2.0) - 1.0), 0.0, 1.0);
    let n17_main = light.main;
    let n21_result = (1.0 - n17_main);
    let n22_result = (n20_result * n21_result);
    let n24_result = (n23_result * vec3<f32>(n22_result));
    return n24_result;
}
const USES_LIGHTS: bool = true;
const CUSTOM_LIGHTING: bool = true;
const OUTLINE: vec4<f32> = vec4<f32>(vec3<f32>(0.04f, 0.03f, 0.06f), 0.04f);
