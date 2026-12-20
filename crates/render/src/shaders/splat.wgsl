// Ground painted with up to four material layers (a Terrain's), blended by their weights, which
// come in the vertex colour (one layer in each of r, g, b and a). Each layer is its image in its
// slot (t0 to t3; a missing image reads as white), repeated every `SPLAT_TILING` world units of the
// texture coordinates and tinted by its colour. The constants before this are the layers':
// SPLAT_COLOR_0..3 (linear RGBA), SPLAT_TILING (one copy of each layer's image, in world units)
// and SPLAT_ROUGHNESS.

fn surface(s: SurfaceIn) -> Surface {
    let w = max(s.color, vec4<f32>(0.0));
    let total = max(w.x + w.y + w.z + w.w, 1e-4);
    let c0 = textureSample(t0, material_sampler, s.uv / SPLAT_TILING.x) * SPLAT_COLOR_0;
    let c1 = textureSample(t1, material_sampler, s.uv / SPLAT_TILING.y) * SPLAT_COLOR_1;
    let c2 = textureSample(t2, material_sampler, s.uv / SPLAT_TILING.z) * SPLAT_COLOR_2;
    let c3 = textureSample(t3, material_sampler, s.uv / SPLAT_TILING.w) * SPLAT_COLOR_3;
    let base = (c0.rgb * w.x + c1.rgb * w.y + c2.rgb * w.z + c3.rgb * w.w) / total;
    let roughness = dot(SPLAT_ROUGHNESS, w) / total;
    return Surface(base, 0.0, roughness, vec3<f32>(0.0), 1.0, s.normal, 1.0);
}

const USES_LIGHTS: bool = false;
const CUSTOM_LIGHTING: bool = false;
const READS_AMBIENT: bool = false;
const MODEL_UV: bool = false;
const OUTLINE: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, 0.0);
