@group(2) @binding(6) var<uniform> material_values: array<vec4<f32>, 64>;
@group(2) @binding(9) var bl_sampler_3: sampler;
@group(2) @binding(10) var bl_sampler_4: sampler;
fn surface(s: SurfaceIn) -> Surface {
    let n6_v = 0.5f;
    let n6_r1 = mix(material_values[0], material_values[1], bl_ramp_step(n6_v, material_values[2].x, material_values[2].y, 0));
    let n6_ramp = n6_r1;
    let n6_color = n6_ramp.rgb;
    let n3_normal = s.normal;
    let n2_direction = s.light_dir;
    let n4_result = dot(n3_normal, n2_direction);
    let n5_v = n4_result;
    let n5_r1 = mix(material_values[3], material_values[4], bl_ramp_step(n5_v, material_values[6].x, material_values[6].y, 1));
    let n5_r2 = mix(n5_r1, material_values[5], bl_ramp_step(n5_v, material_values[6].y, material_values[6].z, 1));
    let n5_ramp = n5_r2;
    let n5_color = n5_ramp.rgb;
    let n5_alpha = n5_ramp.a;
    let n10_result = (n5_color * vec3<f32>(n5_alpha));
    let n11_result = (n6_color + n10_result);
    let n7_sample = textureSample(t0, bl_sampler_3, (vec3<f32>(s.uv, 0.0)).xy);
    let n7_color = n7_sample.rgb;
    let n8_sample = textureSample(t1, bl_sampler_4, (vec3<f32>(s.uv, 0.0)).xy);
    let n8_color = n8_sample.rgb;
    let n12_result = (n7_color + n8_color);
    let n13_result = (n11_result + n12_result);
    let n9_sample = textureSample(t2, material_sampler, (vec3<f32>(s.uv, 0.0)).xy);
    let n9_alpha = n9_sample.a;
    return Surface(vec3<f32>(0.0), 0.0, 1.0, n13_result, n9_alpha, s.normal, 1.0);
}
const EACH_LIGHT: bool = false;
fn bl_each_light(s: SurfaceIn, light: LightIn) -> vec3<f32> {
    return vec3<f32>(0.0);
}
const BENT_NORMAL: bool = false;
fn bl_surface_normal(s: SurfaceIn) -> vec3<f32> {
    return s.normal;
}
const USES_LIGHTS: bool = true;
const CUSTOM_LIGHTING: bool = true;
const READS_AMBIENT: bool = false;
const MODEL_UV: bool = false;
const OUTLINE: vec4<f32> = vec4<f32>(vec3<f32>(0.0f, 0.0f, 0.0f), 0.0f);
