#[path = "../tests/support/game_program.rs"]
pub(crate) mod game_program;

/// Fail before capability-dependent fixtures silently choose the legacy launch path.
pub(crate) fn assert_holder_capability() {
    horizon_platform::mod_package::holder::retain_capability();
    assert!(
        horizon_platform::mod_package::holder::capable(&std::env::current_exe().unwrap()).unwrap(),
        "capability marker missing from this binary (release optimisation?)"
    );
}

#[test]
fn current_binary_retains_holder_capability() {
    assert_holder_capability();
}

/// A `w` × `h` PNG of one colour, as a file holds it.
pub(crate) fn png(w: u32, h: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbaImage::from_pixel(w, h, image::Rgba([40, 160, 90, 255]))
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    bytes
}

/// The size of the picture in `bytes`.
pub(crate) fn dimensions(bytes: &[u8]) -> (u32, u32) {
    let image = image::load_from_memory(bytes).unwrap();
    (image.width(), image.height())
}

/// A loopback HTTP/1.1 fixture. Returning no response closes the connection.
pub(crate) fn serve_http(
    mut reply: impl FnMut(&str, &str, &str, &str) -> Option<(u16, String)> + Send + 'static,
) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            if !reader.read_line(&mut line).is_ok_and(|n| n > 0) {
                continue;
            }
            let mut request = line.split_whitespace();
            let method = request.next().unwrap_or("");
            let path = request.next().unwrap_or("");
            let (mut length, mut auth) = (0, String::new());
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                let header = header.trim_end();
                if header.is_empty() {
                    break;
                }
                let (name, value) = header.split_once(':').unwrap();
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.trim().parse().unwrap(),
                    "authorization" => auth = value.trim().to_owned(),
                    _ => {}
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap();
            if let Some((status, text)) = reply(method, path, &auth, &body) {
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
            }
        }
    });
    base
}
