//! `cargo xtask serve <folder> [port]`: serves a folder (a game exported for the web) on this
//! computer only, to try it in a browser, which does not run a game from a file. It answers range
//! requests (`Range: bytes=…`), as web servers do, so the web player reads its pack's table of
//! contents and then each file it needs, never the whole pack. `--whole` serves without them
//! (`web::serve`), to try how the player does on a server that sends whole files only.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, bail};

/// The longest request head read.
const MAX_HEAD: usize = 16 * 1024;

/// The media type a browser needs for a file.
fn media_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "wasm" => "application/wasm",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

/// The file a request names inside `folder`; nothing outside it.
fn requested(folder: &Path, target: &str) -> Option<PathBuf> {
    let path = target.split(['?', '#']).next()?.trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let relative = Path::new(path);
    relative.components().all(|c| matches!(c, Component::Normal(_))).then(|| folder.join(relative))
}

/// The bytes a `Range` header asks for of a file `total` bytes long, first and last (inclusive):
/// `None` for no range or one this server does not take (several ranges, another unit), which is
/// answered with the whole file; `Some(Err(()))` for one outside the file.
fn range(header: Option<&str>, total: u64) -> Option<Result<(u64, u64), ()>> {
    let spec = header?.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (first, last) = spec.split_once('-')?;
    let (first, last) = (first.trim(), last.trim());
    let asked = match (first.is_empty(), last.is_empty()) {
        // The last n bytes.
        (true, false) => {
            let n: u64 = last.parse().ok()?;
            if n == 0 || total == 0 {
                return Some(Err(()));
            }
            Ok((total.saturating_sub(n), total - 1))
        }
        (false, _) => {
            let first: u64 = first.parse().ok()?;
            let last: u64 = if last.is_empty() { u64::MAX } else { last.parse().ok()? };
            if first >= total || last < first { Err(()) } else { Ok((first, last.min(total - 1))) }
        }
        (true, true) => return None,
    };
    Some(asked)
}

/// The request line and the `Range` header of a request.
fn read_head(stream: &TcpStream) -> std::io::Result<(String, Option<String>)> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut asked = None;
    let mut read = line.len();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() || read > MAX_HEAD {
            break;
        }
        read += header.len();
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("range")
        {
            asked = Some(value.trim().to_owned());
        }
    }
    Ok((line, asked))
}

fn answer(folder: &Path, stream: &mut TcpStream) -> std::io::Result<()> {
    let (line, asked) = read_head(stream)?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let file = requested(folder, target).filter(|f| f.is_file());
    let (Some(file), true) = (file, matches!(method, "GET" | "HEAD")) else {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let mut handle = std::fs::File::open(&file)?;
    let total = handle.metadata()?.len();
    let kind = media_type(&file);
    let (status, first, length, extra) = match range(asked.as_deref(), total) {
        None => ("200 OK", 0, total, String::new()),
        Some(Ok((first, last))) => ("206 Partial Content", first, last - first + 1, format!("Content-Range: bytes {first}-{last}/{total}\r\n")),
        Some(Err(())) => {
            let head = format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return stream.write_all(head.as_bytes());
        }
    };
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\n{extra}Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    if method == "HEAD" {
        return Ok(());
    }
    handle.seek(SeekFrom::Start(first))?;
    std::io::copy(&mut handle.take(length), stream)?;
    Ok(())
}

pub fn serve(folder: &Path, port: u16) -> anyhow::Result<()> {
    if !folder.join("index.html").is_file() {
        bail!("{} has no index.html; give the folder a game was exported into for the web", folder.display());
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).with_context(|| format!("port {port} is taken; give another"))?;
    println!("serve: http://127.0.0.1:{port}/ (this computer only, with range requests; Ctrl+C stops)");
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            if let Err(e) = answer(&folder, &mut stream) {
                eprintln!("serve: {e}");
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{range, requested};
    use std::path::Path;

    #[test]
    fn only_files_inside_the_folder_are_served() {
        let folder = Path::new("out");
        assert_eq!(requested(folder, "/game.pack?x=1"), Some(folder.join("game.pack")));
        for outside in ["/../secret", "/a/../../b", "//c:/windows", "/./x"] {
            assert_eq!(requested(folder, outside), None, "{outside}");
        }
    }

    #[test]
    fn a_range_is_served_as_asked_and_one_outside_the_file_is_refused() {
        assert_eq!(range(Some("bytes=0-15"), 100), Some(Ok((0, 15))));
        assert_eq!(range(Some("bytes=90-"), 100), Some(Ok((90, 99))));
        assert_eq!(range(Some("bytes=90-500"), 100), Some(Ok((90, 99))), "cut at the end");
        assert_eq!(range(Some("bytes=-10"), 100), Some(Ok((90, 99))), "the last bytes");
        assert_eq!(range(Some("bytes=100-"), 100), Some(Err(())));
        assert_eq!(range(Some("bytes=5-2"), 100), Some(Err(())));
        for whole in [None, Some("bytes=0-1,5-6"), Some("lines=1-2"), Some("bytes=-"), Some("bytes=x-y")] {
            assert_eq!(range(whole, 100), None, "{whole:?} gets the whole file");
        }
    }
}
