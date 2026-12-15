// The layers' normal maps, blended by their weights (included only when a layer has one). They come
// as one image in t4 of four quarters, the first layer's at the top left (see `normal_atlas`); a
// layer without a map has a flat quarter. SPLAT_NORMALS is 1 for each layer that has one.

// One layer's normal from its quarter (`corner`, in halves of the image), repeated every `tiling`
// world units. The smaller copies are picked from the repeated coordinates, so the seam where a
// copy wraps does not pick the smallest.
fn splat_normal_of(uv: vec2<f32>, tiling: f32, corner: vec2<f32>) -> vec3<f32> {
    let repeated = uv / tiling;
    let at = (fract(repeated) * 0.98 + 0.01 + corner) * 0.5;
    let raw = textureSampleGrad(t4, material_sampler, at, dpdx(repeated) * 0.49, dpdy(repeated) * 0.49).xyz;
    return raw * 2.0 - vec3<f32>(1.0);
}

// The surface's normal bent by the layers' maps, each by its share `w` of `total`.
fn splat_normal(s: SurfaceIn, w: vec4<f32>, total: f32) -> vec3<f32> {
    let flat = vec3<f32>(0.0, 0.0, 1.0);
    let n0 = select(flat, splat_normal_of(s.uv, SPLAT_TILING.x, vec2<f32>(0.0, 0.0)), SPLAT_NORMALS.x > 0.5);
    let n1 = select(flat, splat_normal_of(s.uv, SPLAT_TILING.y, vec2<f32>(1.0, 0.0)), SPLAT_NORMALS.y > 0.5);
    let n2 = select(flat, splat_normal_of(s.uv, SPLAT_TILING.z, vec2<f32>(0.0, 1.0)), SPLAT_NORMALS.z > 0.5);
    let n3 = select(flat, splat_normal_of(s.uv, SPLAT_TILING.w, vec2<f32>(1.0, 1.0)), SPLAT_NORMALS.w > 0.5);
    // A little of the flat normal keeps a blend that cancels out from being no direction at all.
    let mapped = (n0 * w.x + n1 * w.y + n2 * w.z + n3 * w.w) / total + flat * 1e-4;
    return bl_normal_map(s.normal, s.position, s.uv, normalize(mapped));
}
