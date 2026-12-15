//! `data:` URIs: glTF files may hold their buffers and images inside as base64 text (Blender's
//! "glTF Embedded" format does). Read here, within the same size limit as files.

/// The bytes a `data:` URI holds. Only base64 data is read (glTF writes no other kind).
pub(crate) fn decode(uri: &str) -> Result<Vec<u8>, String> {
    let rest = uri.strip_prefix("data:").ok_or("not a data URI")?;
    let (head, data) = rest.split_once(',').ok_or("a data URI without a comma")?;
    if !head.split(';').any(|part| part.eq_ignore_ascii_case("base64")) {
        return Err("data inside the file must be base64".to_owned());
    }
    if data.len() as u64 / 4 * 3 > super::MAX_FILE_BYTES {
        return Err(format!("data inside the file is larger than {} MiB", super::MAX_FILE_BYTES >> 20));
    }
    base64(data)
}

/// Standard base64 (RFC 4648), padding optional; spaces and line breaks are skipped.
fn base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0u32);
    let mut ended = false;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                ended = true;
                continue;
            }
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("data inside the file is not valid base64".to_owned()),
        };
        if ended {
            return Err("data inside the file goes on after its end".to_owned());
        }
        bits = (bits << 6) | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
            bits &= (1 << held) - 1;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn base64_data_reads_and_broken_data_is_refused() {
        assert_eq!(decode("data:application/octet-stream;base64,AAECAw==").unwrap(), [0, 1, 2, 3]);
        assert_eq!(decode("data:application/gltf-buffer;base64,SGVsbG8").unwrap(), b"Hello", "padding may be left out");
        assert!(decode("data:text/plain,Hello").is_err(), "only base64");
        assert!(decode("data:;base64,AA*A").is_err());
        assert!(decode("data:;base64,AA==AA").is_err(), "nothing after the padding");
        assert!(decode("data:;base64").is_err());
    }
}
