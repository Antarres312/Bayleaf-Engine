//! Gives the Windows player program an icon resource: the engine's logo, at a fixed size and marked,
//! so a game's export can write its own icon over it (`bayleaf_core::program_icon`).

use std::path::PathBuf;

use bayleaf_core::program_icon;

const LOGO: &str = "../../assets/brand/bayleaf-logo.png";

fn main() {
    println!("cargo:rerun-if-changed={LOGO}");
    // Only the Microsoft linker takes a compiled resource file as it is.
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc");
    if !windows || !msvc {
        return;
    }
    let Some(out) = std::env::var_os("OUT_DIR").map(PathBuf::from) else { return };
    let (rgba, width, height) = logo().unwrap_or_else(|| (vec![0; 4], 1, 1));
    let resource = out.join("player-icon.res");
    if std::fs::write(&resource, program_icon::resource_file(&program_icon::icon_data(&rgba, width, height))).is_ok() {
        println!("cargo:rustc-link-arg-bins={}", resource.display());
    }
}

/// The logo as red, green, blue and alpha: where the file has no alpha, white is transparent.
fn logo() -> Option<(Vec<u8>, usize, usize)> {
    let file = std::fs::File::open(LOGO).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let (width, height) = (info.width as usize, info.height as usize);
    let channels = info.color_type.samples();
    let mut rgba = Vec::with_capacity(width * height * 4);
    for pixel in buffer.chunks(channels).take(width * height) {
        let (r, g, b, a) = match channels {
            4 => (pixel[0], pixel[1], pixel[2], pixel[3]),
            3 => {
                let darkest = pixel.iter().copied().min().unwrap_or(255);
                (pixel[0], pixel[1], pixel[2], ((255 - u16::from(darkest)) * 2).min(255) as u8)
            }
            2 => (pixel[0], pixel[0], pixel[0], pixel[1]),
            _ => (pixel[0], pixel[0], pixel[0], 255 - pixel[0]),
        };
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    Some((rgba, width, height))
}
