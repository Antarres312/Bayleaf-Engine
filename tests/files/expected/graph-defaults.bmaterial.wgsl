fn surface(s: SurfaceIn) -> Surface {
    return Surface(vec3<f32>(0.8f, 0.8f, 0.8f), 0.0f, 0.5f, vec3<f32>(0.0f, 0.0f, 0.0f), 1.0f, s.normal, 1.0);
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
