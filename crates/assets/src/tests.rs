use std::path::{Path, PathBuf};

use super::{Image, MeshData, ModelCamera, ModelLightKind, decode_image, decode_png, load_image, load_model, load_model_node, mip_levels, model_nodes};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bayleaf-assets-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A 2 x 1 RGB PNG: red, then blue.
fn png_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255, 0, 0, 0, 0, 255]).unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn png_images_become_rgba_and_broken_files_are_refused() {
    let image = decode_png(&png_bytes()).unwrap();
    assert_eq!((image.width, image.height), (2, 1));
    assert_eq!(image.rgba, [255, 0, 0, 255, 0, 0, 255, 255], "RGB gains an opaque alpha");
    assert!(decode_png(b"not a png").is_err());
    let mut cut = png_bytes();
    cut.truncate(cut.len() / 2);
    assert!(decode_png(&cut).is_err());

    let dir = temp_dir("png");
    std::fs::write(dir.join("a.png"), png_bytes()).unwrap();
    let first = load_image(&dir.join("a.png")).unwrap();
    assert_ne!(first.id, 0);
    std::fs::remove_dir_all(&dir).ok();
}

/// A one-triangle glTF model with its buffer in `tri.bin`, moved up by 2 by its node.
fn write_triangle(dir: &Path, buffer_uri: &str, index: u16) {
    let positions: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]];
    let mut bin: Vec<u8> = positions.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    for i in [0u16, 1, index] {
        bin.extend(i.to_le_bytes());
    }
    bin.extend([0, 0]);
    std::fs::write(dir.join("tri.bin"), &bin).unwrap();
    let gltf = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "translation": [0.0, 2.0, 0.0]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "buffers": [{"uri": buffer_uri, "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, -1], "max": [1, 0, 0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    });
    std::fs::write(dir.join("tri.gltf"), gltf.to_string()).unwrap();
}

#[test]
fn a_gltf_model_loads_with_its_node_transform_and_made_up_normals() {
    let dir = temp_dir("gltf");
    write_triangle(&dir, "tri.bin", 2);
    let mesh = load_model(&dir.join("tri.gltf")).unwrap();
    assert_eq!((mesh.positions.len(), mesh.indices.len()), (3, 3));
    assert!(mesh.positions.iter().all(|p| (p[1] - 2.0).abs() < 1e-6), "the node moves it up by 2");
    assert!(mesh.normals.iter().all(|n| n[1] > 0.99), "a flat triangle facing up: {:?}", mesh.normals);
    assert_eq!(mesh.min, [0.0, 2.0, -1.0]);
    assert_eq!(mesh.max, [1.0, 2.0, 0.0]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hostile_models_are_refused_with_a_reason() {
    let dir = temp_dir("gltf-hostile");
    write_triangle(&dir, "tri.bin", 7);
    assert!(load_model(&dir.join("tri.gltf")).unwrap_err().contains("does not exist"), "an index past the last vertex");
    write_triangle(&dir, "../outside.bin", 2);
    assert!(load_model(&dir.join("tri.gltf")).unwrap_err().contains("next to the model"), "buffers outside the model's folder");
    write_triangle(&dir, "data:application/octet-stream;base64,AAAA", 2);
    assert!(load_model(&dir.join("tri.gltf")).unwrap_err().contains("shorter"), "data inside the file that is too short");
    std::fs::write(dir.join("junk.glb"), b"glTF junk").unwrap();
    assert!(load_model(&dir.join("junk.glb")).is_err());
    assert!(load_model(&dir.join("missing.glb")).is_err());
    std::fs::remove_dir_all(&dir).ok();
}

/// Standard base64 with padding, for data inside test files.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]) } else { '=' });
        }
    }
    out
}

#[test]
fn a_gltf_with_its_buffer_inside_as_text_loads_and_a_compressed_one_says_how_to_export_it() {
    let dir = temp_dir("gltf-embedded");
    write_triangle(&dir, "tri.bin", 2);
    let inside = format!("data:application/octet-stream;base64,{}", base64(&std::fs::read(dir.join("tri.bin")).unwrap()));
    write_triangle(&dir, &inside, 2);
    std::fs::remove_file(dir.join("tri.bin")).unwrap();
    let mesh = load_model(&dir.join("tri.gltf")).unwrap();
    assert_eq!(mesh.indices.len(), 3, "the triangle, read from the text inside the file");
    assert!(super::model_files(&dir.join("tri.gltf")).unwrap().is_empty(), "it names no files beside it");

    for (extension, says) in [("KHR_draco_mesh_compression", "Compression"), ("EXT_meshopt_compression", "meshopt")] {
        let mut gltf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("tri.gltf")).unwrap()).unwrap();
        gltf["extensionsUsed"] = serde_json::json!([extension]);
        gltf["extensionsRequired"] = serde_json::json!([extension]);
        std::fs::write(dir.join("packed.gltf"), gltf.to_string()).unwrap();
        let why = load_model(&dir.join("packed.gltf")).unwrap_err();
        assert!(why.contains(says) && why.contains("export"), "{extension}: {why}");
        assert!(super::model_files(&dir.join("packed.gltf")).is_err());
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A 16 x 8 grey JPEG, written by hand: one channel, quantisation of 1, and Huffman tables with
/// one code each (DC difference 0, end of block), so every pixel is the middle grey 128.
fn grey_jpeg(width: u16) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8];
    b.extend([0xFF, 0xDB, 0x00, 0x43, 0x00]);
    b.extend([1u8; 64]);
    b.extend([0xFF, 0xC0, 0x00, 0x0B, 8, 0x00, 0x08]);
    b.extend(width.to_be_bytes());
    b.extend([1, 1, 0x11, 0]);
    for class in [0x00, 0x10] {
        b.extend([0xFF, 0xC4, 0x00, 0x14, class, 1]);
        b.extend([0u8; 15]);
        b.push(0x00);
    }
    b.extend([0xFF, 0xDA, 0x00, 0x08, 1, 1, 0x00, 0, 63, 0]);
    // Two blocks of "DC 0, end of block" (bits 00 00), padded with ones.
    b.extend([0x0F, 0xFF, 0xD9]);
    b
}

#[test]
fn jpeg_images_decode_by_their_bytes_and_oversized_ones_are_refused() {
    let image = decode_image(&grey_jpeg(16)).unwrap();
    assert_eq!((image.width, image.height), (16, 8));
    assert!(image.rgba.as_chunks::<4>().0.iter().all(|p| p[0].abs_diff(128) <= 2 && p[3] == 255), "grey and opaque");
    assert!(decode_image(&grey_jpeg(9000)).is_err(), "wider than the limit");

    let dir = temp_dir("jpeg");
    // The kind comes from the bytes: a JPEG named .png still loads.
    std::fs::write(dir.join("photo.png"), grey_jpeg(16)).unwrap();
    assert_eq!(load_image(&dir.join("photo.png")).unwrap().width, 16);
    std::fs::remove_dir_all(&dir).ok();
}
#[test]
fn smaller_copies_halve_down_to_one_pixel_and_average_as_light() {
    // A 4 x 3 black and white checkerboard.
    let rgba = (0..12).flat_map(|i| if (i % 4 + i / 4) % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
    let levels = mip_levels(&Image::new(1, 4, 3, rgba));
    let sizes: Vec<(u32, u32)> = levels.iter().map(|(w, h, _)| (*w, *h)).collect();
    assert_eq!(sizes, [(2, 1), (1, 1)]);
    assert!(levels.iter().all(|(w, h, p)| p.len() == (*w * *h * 4) as usize));
    let grey = levels[0].2[0];
    assert!(grey > 160, "half black, half white is light grey as light, not 128: {grey}");
    assert_eq!(levels[0].2[3], 255, "opaque stays opaque");
}
#[test]
fn a_gltf_material_gives_its_colour_metal_roughness_and_image() {
    let dir = temp_dir("gltf-material");
    write_triangle(&dir, "tri.bin", 2);
    let mut gltf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("tri.gltf")).unwrap()).unwrap();
    gltf["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
    gltf["materials"] = serde_json::json!([{ "pbrMetallicRoughness": {
        "baseColorFactor": [0.2, 0.8, 0.1, 1.0], "metallicFactor": 0.25, "roughnessFactor": 0.75, "baseColorTexture": { "index": 0 },
        "metallicRoughnessTexture": { "index": 0 }
    }, "normalTexture": { "index": 0 } }]);
    gltf["textures"] = serde_json::json!([{ "source": 0 }]);
    gltf["images"] = serde_json::json!([{ "uri": "colour.png" }]);
    std::fs::write(dir.join("colour.png"), png_bytes()).unwrap();
    std::fs::write(dir.join("tri.gltf"), gltf.to_string()).unwrap();
    let mesh = load_model(&dir.join("tri.gltf")).unwrap();
    let material = mesh.material.unwrap();
    assert_eq!(material.base_color, [0.2, 0.8, 0.1, 1.0]);
    assert_eq!((material.metallic, material.roughness), (0.25, 0.75));
    let image = material.image.unwrap();
    assert_eq!(image.width, 2);
    assert_ne!(image.id, mesh.id, "the image has an id of its own for the GPU cache");
    assert!(material.metal_roughness.is_some() && material.normal.is_some(), "the metal/roughness and normal images load too");

    gltf["images"] = serde_json::json!([{ "uri": "../outside.png" }]);
    std::fs::write(dir.join("tri.gltf"), gltf.to_string()).unwrap();
    assert!(load_model(&dir.join("tri.gltf")).unwrap_err().contains("next to the model"), "images outside the model's folder");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn import_settings_beside_a_model_scale_and_turn_it_and_reload_it_when_changed() {
    use super::AssetCache;
    use super::import::{ImportSettings, UpAxis, settings_path};
    let dir = temp_dir("import-settings");
    write_triangle(&dir, "tri.bin", 2);
    let model = dir.join("tri.gltf");
    let mut cache = AssetCache::new();
    let plain = cache.model(&model).unwrap();
    assert!(plain.max[1] > 1.9, "the node lifts it along Y");

    let mut settings = ImportSettings::defaults_for(&model).unwrap();
    let m = settings.model.as_mut().unwrap();
    m.scale = 3.0;
    m.up_axis = UpAxis::Z;
    // Each write later than the one before, as an edit is: the file system's clock may be coarser than the test.
    let write_later = |text: &str, seconds: u64| {
        std::fs::write(settings_path(&model), text).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(seconds);
        std::fs::File::options().write(true).open(settings_path(&model)).unwrap().set_modified(later).unwrap();
    };
    write_later(&settings.to_text(), 1);
    let turned = cache.model(&model).unwrap();
    assert_ne!(turned.id, plain.id, "new settings make it a new model");
    // Up along Z becomes up along Y: what the node lifted along Y now points away from the viewer.
    assert!(turned.max[1] < 0.5 && turned.min[2] < -5.0, "scaled and turned: {:?} to {:?}", turned.min, turned.max);
    let size = |m: &super::MeshData| (0..3).map(|i| m.max[i] - m.min[i]).fold(0.0f32, f32::max);
    assert!(size(&turned) > size(&plain) * 2.0, "scaled up");

    write_later("{ broken", 2);
    let broken = cache.model(&model).unwrap_err();
    assert!(broken.contains("import settings"), "{broken}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_image_without_mipmaps_in_its_settings_says_so() {
    use super::import::{ImportSettings, settings_path};
    let dir = temp_dir("import-image");
    let path = dir.join("a.png");
    std::fs::write(&path, png_bytes()).unwrap();
    assert!(load_image(&path).unwrap().mipmaps, "on unless turned off");
    let mut settings = ImportSettings::defaults_for(&path).unwrap();
    settings.image.as_mut().unwrap().mipmaps = false;
    std::fs::write(settings_path(&path), settings.to_text()).unwrap();
    assert!(!load_image(&path).unwrap().mipmaps);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_exr_picture_s_linear_light_becomes_srgb_and_broken_ones_are_refused() {
    // 2 x 1: linear half grey, then black, as an uncompressed OpenEXR file.
    let linear: [f32; 256] = std::array::from_fn(|i| i as f32 / 255.0);
    let rgba = [128, 128, 128, 255, 0, 0, 0, 255];
    let exr = craft_exr::rgba8::write_rgba8(&rgba, 2, 1, true, craft_exr::rgba8::Compression::None, &linear).unwrap();
    let image = decode_image(&exr).unwrap();
    assert_eq!((image.width, image.height), (2, 1));
    let grey = image.rgba[0];
    assert!(grey > 170 && grey < 200, "linear half grey is stored as its sRGB number: {grey}");
    assert_eq!(&image.rgba[4..7], &[0, 0, 0]);
    assert!(image.light.is_none(), "nothing brighter than 1: the 8-bit picture is all there is");
    assert!(decode_image(&exr[..exr.len() / 2]).is_err(), "a cut file is refused");

    // 2 x 2: light four times as bright as white in one corner, kept as it is beside the clipped
    // picture, and averaged as light into the smaller copies.
    let bright: [f32; 256] = std::array::from_fn(|i| i as f32 / 255.0 * 4.0);
    let rgba = [255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
    let exr = craft_exr::rgba8::write_rgba8(&rgba, 2, 2, true, craft_exr::rgba8::Compression::None, &bright).unwrap();
    let image = decode_image(&exr).unwrap();
    assert_eq!(image.rgba[0], 255, "the preview clips at white");
    let light = image.light.as_deref().expect("light above 1 is kept");
    let first = half::f16::from_bits(light[0]).to_f32();
    assert!((first - 4.0).abs() < 0.01, "{first}");
    let levels = super::light_levels(&image);
    assert_eq!(levels.len(), 1);
    let average = half::f16::from_bits(levels[0].2[0]).to_f32();
    assert!((average - 1.0).abs() < 0.01, "one corner of four, four times white: as bright as white: {average}");
}

#[test]
fn an_obj_model_reads_its_material_library_and_image_beside_it() {
    let dir = temp_dir("obj");
    // A square of two triangles, its material red with an image, and a second part with none.
    std::fs::write(
        dir.join("square.obj"),
        "mtllib square.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl Red\nf 1/1 2/2 3/3 4/4\nusemtl Missing\nf 1/1 3/3 4/4\n",
    )
    .unwrap();
    std::fs::write(dir.join("square.mtl"), "newmtl Red\nKd 1 0 0\nmap_Kd red.png\nnewmtl Missing\nKd 0 0 1\nmap_Kd C:\\Artists\\gone.png\n").unwrap();
    std::fs::write(dir.join("red.png"), png_bytes()).unwrap();
    let model = load_model(&dir.join("square.obj")).unwrap();
    assert_eq!(model.indices.len(), 9, "a quad becomes two triangles, then one more");
    assert_eq!(model.parts.len(), 2, "one run per material");
    let red = model.parts[0].material.as_ref().unwrap();
    assert!(red.base_color[0] > 0.9 && red.base_color[2] < 0.1 && red.image.is_some(), "{red:?}");
    assert!(model.parts[1].material.as_ref().unwrap().image.is_none());
    assert!(model.warnings.iter().any(|w| w.contains("gone.png")), "an image that is not there is said: {:?}", model.warnings);
    let mut files = super::model_files(&dir.join("square.obj")).unwrap();
    files.sort();
    assert_eq!(files, [PathBuf::from("red.png"), PathBuf::from("square.mtl")], "what an export copies with it");
    // Broken and hostile models are refused with a reason.
    std::fs::write(dir.join("bad.obj"), "v 0 0 0\nf 1 2 3\n").unwrap();
    assert!(load_model(&dir.join("bad.obj")).is_err(), "a face naming vertices that are not there");
    std::fs::write(dir.join("empty.obj"), "# nothing\n").unwrap();
    assert!(load_model(&dir.join("empty.obj")).is_err(), "a model with nothing to draw");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_fbx_model_stands_up_in_metres_as_its_file_says() {
    // A spike 100 centimetres tall along the file's Z, which is up there.
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    let model = load_model(&files.join("fbx-zup-cm.fbx")).unwrap();
    let size: Vec<f32> = (0..3).map(|i| model.max[i] - model.min[i]).collect();
    assert!((size[1] - 1.0).abs() < 1e-4 && (size[0] - 1.0).abs() < 1e-4, "a metre tall along Y and a metre wide: {size:?}");
    let tip = model.positions.iter().max_by(|a, b| a[1].total_cmp(&b[1])).unwrap();
    assert!(tip[0].abs() < 1e-4 && tip[2].abs() < 1e-4, "the tip is the top, over the middle of the base: {tip:?}");
    assert_eq!(model.indices.len(), 18, "the square base is two triangles, the sides four");
    let red = model.material.as_ref().unwrap();
    assert!(red.base_color[0] > 0.9 && red.base_color[1] < 0.1, "{red:?}");
    assert!(load_model(&files.join("bad-fbx-no-geometry.fbx")).is_err(), "a model with nothing to draw is refused");
}

#[test]
fn a_data_image_averages_its_numbers_and_compression_keeps_every_level_in_blocks() {
    let checker: Vec<u8> = (0..16).flat_map(|i| if (i % 4 + i / 4) % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
    let colour = mip_levels(&Image::new(1, 4, 4, checker.clone()))[0].2[0];
    let data = mip_levels(&Image { data: true, ..Image::new(1, 4, 4, checker.clone()) })[0].2[0];
    assert!(data.abs_diff(128) <= 1 && colour > data + 40, "numbers average as numbers ({data}), colours as light ({colour})");

    let image = Image::new(1, 8, 8, checker.repeat(4));
    let bc1 = super::compress(&image, super::import::Compression::Bc1).unwrap();
    let sizes: Vec<usize> = bc1.levels.iter().map(Vec::len).collect();
    assert_eq!(sizes, [32, 8, 8, 8], "8 x 8 down to 1 x 1, 8 bytes a 4 x 4 block");
    let bc3 = super::compress(&image, super::import::Compression::Bc3).unwrap();
    assert!(bc3.levels[0].len() == bc1.levels[0].len() * 2, "BC3 keeps twice the bytes, for smooth alpha");
    assert!(super::compress(&Image::new(1, 6, 4, vec![0; 96]), super::import::Compression::Bc1).is_err(), "sides must be multiples of 4");
}

/// A glTF triangle on node 1 (a child of node 0) and an animation "Slide" moving node 1 from x 0
/// to x 2 over a second. With `skinned`, the triangle's vertices instead follow joint node 1 of a
/// skin, from a mesh on node 0.
fn animated_triangle(dir: &Path, skinned: bool) -> PathBuf {
    let mut bin: Vec<u8> = Vec::new();
    let f32s = |values: &[f32], bin: &mut Vec<u8>| values.iter().for_each(|v| bin.extend(v.to_le_bytes()));
    f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], &mut bin); // positions: 0..36
    f32s(&[0.0, 1.0], &mut bin); // key times: 36..44
    f32s(&[0.0, 0.0, 0.0, 2.0, 0.0, 0.0], &mut bin); // translations: 44..68
    for _ in 0..3 {
        bin.extend([1u8, 0, 0, 0]); // joints: 68..80 (joint 1 of the skin is node 1)
    }
    f32s(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0], &mut bin); // weights: 80..128
    std::fs::write(dir.join("slide.bin"), &bin).unwrap();
    let mut attributes = serde_json::json!({ "POSITION": 0 });
    if skinned {
        attributes["JOINTS_0"] = serde_json::json!(3);
        attributes["WEIGHTS_0"] = serde_json::json!(4);
    }
    let nodes =
        if skinned { serde_json::json!([{ "children": [1], "mesh": 0, "skin": 0 }, {}]) } else { serde_json::json!([{ "children": [1] }, { "mesh": 0 }]) };
    let gltf = serde_json::json!({
        "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }], "nodes": nodes,
        "meshes": [{ "primitives": [{ "attributes": attributes }] }],
        "skins": if skinned { serde_json::json!([{ "joints": [0, 1] }]) } else { serde_json::json!([]) },
        "animations": [{ "name": "Slide", "channels": [{ "sampler": 0, "target": { "node": 1, "path": "translation" } }],
            "samplers": [{ "input": 1, "output": 2 }] }],
        "buffers": [{ "uri": "slide.bin", "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 36 }, { "buffer": 0, "byteOffset": 36, "byteLength": 8 },
            { "buffer": 0, "byteOffset": 44, "byteLength": 24 }, { "buffer": 0, "byteOffset": 68, "byteLength": 12 },
            { "buffer": 0, "byteOffset": 80, "byteLength": 48 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] },
            { "bufferView": 1, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1] },
            { "bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3" },
            { "bufferView": 3, "componentType": 5121, "count": 3, "type": "VEC4" },
            { "bufferView": 4, "componentType": 5126, "count": 3, "type": "VEC4" }
        ]
    });
    let path = dir.join(if skinned { "skinned.gltf" } else { "slide.gltf" });
    std::fs::write(&path, gltf.to_string()).unwrap();
    path
}

#[test]
fn a_model_s_animation_moves_its_parts_and_its_skin() {
    let dir = temp_dir("animated");
    for skinned in [false, true] {
        let model = load_model(&animated_triangle(&dir, skinned)).unwrap();
        let skeleton = model.skeleton.as_ref().expect("an animated model keeps its skeleton");
        let slide = skeleton.animation("Slide").unwrap();
        assert_eq!(skeleton.animation(""), Some(slide), "no name picks the first");
        assert!((skeleton.animations[slide].duration - 1.0).abs() < 1e-6);
        let x = |mesh: &super::MeshData| mesh.positions[1][0];
        assert!((x(&model) - 1.0).abs() < 1e-5, "at rest where it was made (skinned: {skinned})");
        let half = skeleton.posed(&model, Some(slide), 0.5, false, 7, 1);
        assert!((x(&half) - 2.0).abs() < 1e-4, "half way, a unit along (skinned: {skinned}): {}", x(&half));
        let looped = skeleton.posed(&model, Some(slide), 1.25, true, 7, 2);
        assert!((x(&looped) - 1.5).abs() < 1e-4, "looping wraps round: {}", x(&looped));
        let held = skeleton.posed(&model, Some(slide), 3.0, false, 7, 3);
        assert!((x(&held) - 3.0).abs() < 1e-4, "not looping, it stays at the end: {}", x(&held));
        assert!(half.max[0] > model.max[0], "its box follows");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_model_s_nodes_come_parents_first_and_each_node_s_mesh_stays_in_its_own_space() {
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    let model = files.join("gltf-hierarchy.gltf");
    let nodes = model_nodes(&model).unwrap();
    let index = |name: &str| nodes.iter().position(|n| n.name == name).unwrap_or_else(|| panic!("no {name} in {nodes:?}"));
    for (i, node) in nodes.iter().enumerate() {
        assert!(node.parent.is_none_or(|p| p < i), "{} comes after its parent", node.name);
    }
    assert_eq!(nodes[index("Tip")].parent, Some(index("Arm")));
    assert_eq!(nodes[index("Arm")].parent, Some(index("Base")));
    assert!(nodes.iter().all(|n| n.name != "Elsewhere"), "only the scene the file opens with is placed");
    assert!(nodes.iter().any(|n| n.name.starts_with("Node ") && n.parent.is_none()), "a node without a name gets one");
    // Base and Tip draw the same mesh: alone, each is that mesh where the file wrote it.
    let base = load_model_node(&model, "Base").unwrap();
    let tip = load_model_node(&model, "Tip").unwrap();
    assert_eq!(base.positions, tip.positions, "a node's mesh is in its own space, without its place in the tree");
    assert_ne!(base.id, tip.id, "each node is its own mesh to the cache");
    let whole = load_model(&model).unwrap();
    assert!(whole.positions.len() > base.positions.len(), "the whole model is every node's triangles");
    assert!(load_model_node(&model, "Nowhere").is_err(), "a node the file does not have is refused");
    assert!(model_nodes(&files.join("gltf-skinned.gltf")).is_err(), "a skinned model stays one object");
}

#[test]
fn a_model_s_nodes_placed_by_their_transforms_stand_where_the_whole_model_does() {
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    // The second turns Z up to Y up and scales by its import settings.
    for name in ["gltf-hierarchy.gltf", "gltf-zup.gltf"] {
        let model = files.join(name);
        let nodes = model_nodes(&model).unwrap();
        let mut world: Vec<glam::Mat4> = Vec::new();
        let (mut min, mut max) = (glam::Vec3::MAX, glam::Vec3::MIN);
        for node in &nodes {
            let own = glam::Mat4::from_scale_rotation_translation(node.scale.into(), glam::Quat::from_array(node.rotation), node.translation.into());
            world.push(node.parent.map_or(own, |p| world[p] * own));
            if node.mesh {
                for p in load_model_node(&model, &node.name).unwrap().positions {
                    let p = world[world.len() - 1].transform_point3(p.into());
                    (min, max) = (min.min(p), max.max(p));
                }
            }
        }
        let whole = load_model(&model).unwrap();
        assert!(
            min.abs_diff_eq(whole.min.into(), 1e-4) && max.abs_diff_eq(whole.max.into(), 1e-4),
            "{name}: {min}..{max} against {:?}..{:?}",
            whole.min,
            whole.max
        );
    }
}

#[test]
fn a_model_s_lights_and_cameras_come_in_the_engine_s_units() {
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    let nodes = model_nodes(&files.join("gltf-lights.gltf")).unwrap();
    let node = |name: &str| nodes.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("no {name} in {nodes:?}"));
    let light = |name: &str| node(name).light.clone().unwrap_or_else(|| panic!("{name} has no light"));
    // Lux and candela become the engine's radiometric units: brighter in the file stays brighter.
    let (sun, bulb, torch) = (light("Sun"), light("Lamp"), light("Torch"));
    assert_eq!(sun.kind, ModelLightKind::Sun);
    assert!(sun.intensity > bulb.intensity && torch.intensity > bulb.intensity && bulb.intensity > 0.0, "{sun:?} {bulb:?} {torch:?}");
    assert!(bulb.range > 1.0, "a light without a range reaches as far as it is seen: {bulb:?}");
    assert!((torch.range - 7.0).abs() < 1e-4, "the file's range stays");
    let ModelLightKind::Spot { angle, softness } = torch.kind else { panic!("the torch is a spot light: {torch:?}") };
    assert!(angle > 40.0 && angle < 50.0 && softness > 0.0 && softness < 1.0, "{angle} {softness}");
    assert!(node("Broken").light.is_none(), "a light no light can be is left out");
    assert!(node("Torch").parent.is_some(), "a light on a child node stays on it");
    assert!(matches!(node("Eye").camera, Some(ModelCamera::Perspective { far: None, .. })), "{:?}", node("Eye").camera);
    assert!(matches!(node("Map").camera, Some(ModelCamera::Orthographic { size, .. }) if (size - 4.5).abs() < 1e-4), "{:?}", node("Map").camera);
}

#[test]
fn morph_targets_of_several_meshes_mix_by_name_and_animations_weigh_them() {
    use crate::morph::morphed;
    use crate::shading::{Normals, shaded};
    let files = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/files/assets");
    let model = load_model(&files.join("gltf-morph.gltf")).unwrap();
    let names: Vec<&str> = model.morphs.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Smile", "Wide"], "the brow's Smile is the face's");
    assert!(model.morph_weights[0] > 0.0 && model.morph_weights[1] == 0.0, "the file's weights: {:?}", model.morph_weights);
    let y = |mesh: &MeshData, i: usize| mesh.positions[i][1];

    // At full Smile the face's corner and the brow (scaled twice by its node) rise as far.
    let smiling = morphed(&model, &[1.0, 0.0], 7, 1);
    assert!(smiling.morphs.is_empty() && smiling.id == 7);
    let rise = |i: usize| y(&smiling, i) - y(&model, i);
    assert!((rise(2) - 1.0).abs() < 1e-4 && (rise(4) - 1.0).abs() < 1e-4, "{} {}", rise(2), rise(4));
    assert!(rise(0).abs() < 1e-6, "a vertex no morph moves stays");
    assert!(smiling.max[1] > model.max[1], "the box grows with the vertices");
    // The face is skinned: what the skeleton moves is the morphed bound pose, so skinning at rest
    // gives the same.
    let skeleton = model.skeleton.as_ref().unwrap();
    let matrices = skeleton.skin_matrices(&skeleton.pose(None, 0.0));
    let skinned = skeleton.skin_on_cpu(&smiling, &matrices, 8, 1);
    assert!((y(&skinned, 2) - y(&smiling, 2)).abs() < 1e-4, "{} {}", y(&skinned, 2), y(&smiling, 2));

    // An animation's keys weigh the morphs; halfway between its keys, halfway between weights.
    let talk = skeleton.animation("Talk").unwrap();
    let pose = skeleton.sampled(talk, 0.5);
    assert!((pose.weights[0] - 0.5).abs() < 1e-4 && (pose.weights[1] - 0.25).abs() < 1e-4, "{:?}", pose.weights);
    assert_eq!(skeleton.rest_pose().weights, model.morph_weights);

    // Flat shading copies vertices; a morph moves every copy.
    let flat = shaded(&model, Normals::Flat);
    let flat_smile = morphed(&flat, &[1.0, 0.0], 9, 1);
    let moved = flat.positions.iter().zip(&flat_smile.positions).filter(|(a, b)| (b[1] - a[1] - 1.0).abs() < 1e-4).count();
    assert_eq!(moved, 3, "the face's corner is in two triangles, the brow's in one");
}

/// A model of a ground square and a rock with a simpler level: the square again for the full
/// rock, one triangle for the simpler one; `animated` adds an animation moving the ground.
fn rock_with_levels(dir: &Path, animated: bool) -> PathBuf {
    let square: [[f32; 3]; 4] = [[-1.0, 0.0, -1.0], [1.0, 0.0, -1.0], [1.0, 0.0, 1.0], [-1.0, 0.0, 1.0]];
    let mut bin: Vec<u8> = square.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    for i in [0u16, 2, 1, 0, 3, 2, 0, 2, 1, 0] {
        bin.extend(i.to_le_bytes());
    }
    bin.extend([0f32, 1.0].iter().flat_map(|f| f.to_le_bytes()));
    bin.extend([0f32, 0.0, 0.0, 0.0, 1.0, 0.0].iter().flat_map(|f| f.to_le_bytes()));
    let mut gltf = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1, 2]}],
        "nodes": [
            {"name": "Ground", "mesh": 0},
            {"name": "Rock_LOD0", "mesh": 0, "translation": [3.0, 0.0, 0.0]},
            {"name": "Rock_LOD1", "mesh": 1, "translation": [3.0, 0.0, 0.0]}
        ],
        "meshes": [
            {"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]},
            {"primitives": [{"attributes": {"POSITION": 0}, "indices": 2}]}
        ],
        "buffers": [{"uri": format!("data:application/octet-stream;base64,{}", base64(&bin)), "byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 12},
            {"buffer": 0, "byteOffset": 60, "byteLength": 6},
            {"buffer": 0, "byteOffset": 68, "byteLength": 8},
            {"buffer": 0, "byteOffset": 76, "byteLength": 24}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-1, 0, -1], "max": [1, 0, 1]},
            {"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5123, "count": 3, "type": "SCALAR"},
            {"bufferView": 3, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
            {"bufferView": 4, "componentType": 5126, "count": 2, "type": "VEC3"}
        ]
    });
    if animated {
        gltf["animations"] = serde_json::json!([{"name": "Slide", "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}], "samplers": [{"input": 3, "output": 4}]}]);
    }
    let path = dir.join(if animated { "animated-rock.gltf" } else { "rock.gltf" });
    std::fs::write(&path, gltf.to_string()).unwrap();
    path
}

#[test]
fn nodes_named_for_levels_of_detail_give_a_model_simpler_copies_and_are_not_objects_of_their_own() {
    let dir = temp_dir("levels");
    let model = rock_with_levels(&dir, false);
    let whole = load_model(&model).unwrap();
    assert_eq!(whole.indices.len(), 12, "the ground and the full rock");
    assert_eq!(whole.levels.len(), 1);
    assert_eq!(whole.levels[0].indices.len(), 9, "the ground and the simpler rock");
    assert!(whole.levels[0].max[0] > 3.5, "the simpler rock stands where the full one does");
    assert_ne!(whole.levels[0].id, whole.id, "each level is its own mesh to the cache");
    assert!(whole.detail_size > 0.0, "it says when to switch");

    let nodes = model_nodes(&model).unwrap();
    let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["Ground", "Rock_LOD0"], "the simpler rock comes with the full one");
    let rock = load_model_node(&model, "Rock_LOD0").unwrap();
    assert_eq!((rock.indices.len(), rock.levels.len()), (6, 1));
    assert_eq!(rock.levels[0].indices.len(), 3);
    assert!(load_model_node(&model, "Ground").unwrap().levels.is_empty());

    // An animated model's simpler level moves with the same pose as its full one.
    let animated = load_model(&rock_with_levels(&dir, true)).unwrap();
    assert_eq!((animated.indices.len(), animated.levels.len()), (12, 1));
    let simpler = &animated.levels[0];
    let (Some(full), Some(skeleton)) = (&animated.skeleton, &simpler.skeleton) else { panic!("both levels have the skeleton") };
    assert_eq!(full.nodes.len(), skeleton.nodes.len(), "the same nodes, so one pose fits both");
    let slide = skeleton.animation("Slide").expect("the simpler level plays the full one's animations");
    let moved = |mesh: &crate::MeshData, skeleton: &crate::skeleton::Skeleton| {
        let posed = skeleton.posed(mesh, Some(slide), 1.0, false, 7, 1);
        posed.positions.iter().zip(&mesh.positions).map(|(a, b)| glam::Vec3::from(*a).distance(glam::Vec3::from(*b))).fold(0.0, f32::max)
    };
    assert!(moved(simpler, skeleton) > 0.5 && (moved(simpler, skeleton) - moved(&animated, full)).abs() < 1e-3, "it slides as far as the full rock");
    assert!(animated.warnings.iter().all(|w| !w.contains("levels of detail")), "{:?}", animated.warnings);
    std::fs::remove_dir_all(&dir).ok();
}

/// A picture with a stand-in (in the language the game plays in) loads as the stand-in, and one
/// already in the cache follows when the stand-in comes or goes, even when both files have the
/// same time.
#[test]
fn a_picture_with_a_stand_in_loads_as_it_and_the_cache_follows_a_change() {
    use super::AssetCache;
    let dir = temp_dir("stand-in");
    let (title, polish) = (dir.join("title.png"), dir.join("title.pl.png"));
    std::fs::write(&title, png_bytes()).unwrap();
    std::fs::write(&polish, super::encode_png(1, 1, &[0, 255, 0, 255]).unwrap()).unwrap();
    let same = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    for file in [&title, &polish] {
        std::fs::File::options().write(true).open(file).unwrap().set_modified(same).unwrap();
    }
    let mut cache = AssetCache::new();
    let english = cache.image(&title).unwrap();
    assert_eq!(english.width, 2);
    bayleaf_core::files::set_stand_ins(&dir, [(title.clone(), polish.clone())].into_iter().collect());
    let shown = cache.image(&title).unwrap();
    assert_eq!((shown.width, &shown.rgba[..]), (1, &[0, 255, 0, 255][..]), "the stand-in's pixels");
    assert_ne!(shown.id, english.id, "a picture of its own, so what drew the other one draws it anew");
    assert_eq!(load_image(&title).unwrap().width, 1, "loading it outright reads the stand-in too");
    bayleaf_core::files::set_stand_ins(&dir, std::collections::BTreeMap::new());
    assert_eq!(cache.image(&title).unwrap().width, 2, "back to the file itself");
    std::fs::remove_dir_all(&dir).ok();
}

/// Over its budget, the cache lets go of the images nothing holds that were asked for longest ago;
/// one asked for in this frame, or held, stays, and one whose file is gone goes whatever the budget.
#[test]
fn trimming_lets_go_of_the_images_used_longest_ago_and_of_those_whose_file_is_gone() {
    use super::AssetCache;
    let dir = temp_dir("trim");
    let files: Vec<PathBuf> = ["a", "b", "c"].iter().map(|n| dir.join(format!("{n}.png"))).collect();
    for file in &files {
        std::fs::write(file, png_bytes()).unwrap();
    }
    let mut cache = AssetCache::new();
    let held = cache.image(&files[0]).unwrap();
    for file in &files[1..] {
        cache.next_frame();
        cache.image(file).unwrap();
    }
    let one = cache.kept()[0].bytes;
    assert_eq!(cache.trim(0, 0), 0, "no budget and every file there: all stay");
    assert_eq!(cache.trim(one, 0), 1, "down to one image's bytes: b, used longest ago and not held, goes");
    let kept = |cache: &AssetCache| {
        let mut paths: Vec<PathBuf> = cache.kept().into_iter().map(|k| k.path).collect();
        paths.sort();
        paths
    };
    assert_eq!(kept(&cache), vec![files[0].clone(), files[2].clone()], "a is held, c was asked for in this frame");
    drop(held);
    cache.next_frame();
    std::fs::remove_file(&files[0]).unwrap();
    assert_eq!(cache.trim(0, 0), 1, "a's file gone: it goes whatever the budget");
    assert_eq!(kept(&cache), vec![files[2].clone()]);
    std::fs::remove_dir_all(&dir).ok();
}
