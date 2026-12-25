//! Compiler guidance for declared internals and lossy stderr line reading.
use std::io::BufRead;

/// Reads the lines of `reader`, ended by `\n`, `\r\n` or a lone `\r`, substituting U+FFFD for
/// invalid UTF-8 sequences so malformed compiler output never aborts reading subsequent
/// diagnostics. Cargo redraws its progress bar with a lone `\r`: each one is handed on as it is
/// drawn, not with the next `\n`, which a long compile keeps back (#28585). A blank line ended so
/// only wipes the bar and is left out.
pub(super) fn for_each_lossy_line(
    mut reader: impl BufRead,
    mut on_line: impl FnMut(String),
) -> std::io::Result<()> {
    let mut raw = Vec::new();
    // Whether the last byte was a `\r`.
    let mut returned = false;
    loop {
        let chunk = match reader.fill_buf() {
            Ok(chunk) => chunk,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if chunk.is_empty() {
            if !raw.is_empty() {
                on_line(String::from_utf8_lossy(&raw).into_owned());
            }
            return Ok(());
        }
        let read = chunk.len();
        for &byte in chunk {
            match byte {
                // The end of a `\r\n`: its line went out with the `\r`.
                b'\n' if returned => {}
                b'\r' if !raw.is_empty() && raw.trim_ascii().is_empty() => raw.clear(),
                b'\n' | b'\r' => {
                    on_line(String::from_utf8_lossy(&raw).into_owned());
                    raw.clear();
                }
                _ => raw.push(byte),
            }
            returned = byte == b'\r';
        }
        reader.consume(read);
    }
}

pub(super) fn with_internals_hint(error: String) -> String {
    if error.contains("internals")
        && ["E0432", "E0433", "E0603"]
            .iter()
            .any(|code| error.contains(code))
    {
        format!(
            "{error}\n{}",
            crate::i18n::tr(
                "Game internals must be declared: run cargo horizon-mod internals sync in the mod's folder, then build again."
            )
        )
    } else {
        error
    }
}

/// What to do when Cargo couldn't give a crate's file its 1970 time (#16702): the Cargo home is on
/// FAT32 or exFAT, where it stays only when it couldn't move (`rust_toolchain::cargo_home`). Cargo
/// itself names neither the drive nor a way out ("The parameter is incorrect", os error 87).
pub(super) fn with_file_times_hint(error: String) -> String {
    if error.contains("failed to set mtime") && error.contains("(os error 87)") {
        format!("{error}\n{}", crate::i18n::tr("The drive the launcher's build folder is on (FAT32 or exFAT, as on many portable drives) can't store the 1970 file times some crates carry. Move the launcher's data to an NTFS drive in Settings > Data folder, then build again."))
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Read};

    /// Cargo's words on a FAT32 or exFAT Cargo home, in a Windows set to Chinese (the report in
    /// #16702): the hint says what to do; another failure is left as it was.
    #[test]
    fn a_crate_time_the_drive_cant_store_says_what_to_do() {
        let cargo = "error: failed to unpack package `itoa v0.4.8`\n…\nCaused by:\n  failed to set mtime for `E:\\Games\\Horizon-data\\launcher\\cargo\\registry\\src\\index.crates.io-1949cf8c6b5b557f\\itoa-0.4.8\\.cargo_vcs_info.json`\n\nCaused by:\n  参数错误。 (os error 87)";
        let hinted = super::with_file_times_hint(cargo.to_owned());
        assert!(hinted.starts_with(cargo));
        assert!(hinted.contains("NTFS"), "{hinted}");
        let other = "error: failed to set mtime for `x`: Access is denied. (os error 5)";
        assert_eq!(super::with_file_times_hint(other.to_owned()), other);
    }

    #[test]
    fn lossy_line_reader_replaces_bad_bytes_and_retries_interrupted() {
        struct FlakyReader<'a> {
            chunks: &'a [std::io::Result<&'a [u8]>],
            index: usize,
        }
        impl Read for FlakyReader<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let Some(chunk) = self.chunks.get(self.index) else {
                    return Ok(0);
                };
                self.index += 1;
                match chunk {
                    Ok(bytes) => {
                        let n = bytes.len().min(buf.len());
                        buf[..n].copy_from_slice(&bytes[..n]);
                        Ok(n)
                    }
                    Err(err) => Err(std::io::Error::new(err.kind(), err.to_string())),
                }
            }
        }

        let chunks = [
            Ok(b"bad \xff" as &[u8]),
            Err(std::io::Error::from(std::io::ErrorKind::Interrupted)),
            Ok(b"\xfe bytes\r\n   Compiling foo v0.1.0\nerror[E0425]: missing\nwarning: unterminated"),
        ];
        let mut seen = Vec::new();
        for_each_lossy_line(
            BufReader::new(FlakyReader {
                chunks: &chunks,
                index: 0,
            }),
            |line| seen.push(line),
        )
        .unwrap();
        assert_eq!(
            seen,
            vec![
                "bad \u{FFFD}\u{FFFD} bytes",
                "   Compiling foo v0.1.0",
                "error[E0425]: missing",
                "warning: unterminated",
            ]
        );

        // Cargo's bar is handed on while cargo is still compiling, before any `\n` (#28585).
        let drawn = [
            Ok(b"   Compiling b v1\r\n\r\n   Building [=> ] 1/3: b    \r" as &[u8]),
            Err(std::io::Error::other("still compiling")),
        ];
        let mut seen = Vec::new();
        let bar = FlakyReader {
            chunks: &drawn,
            index: 0,
        };
        for_each_lossy_line(BufReader::new(bar), |line| seen.push(line)).unwrap_err();
        assert_eq!(
            seen,
            ["   Compiling b v1", "", "   Building [=> ] 1/3: b    "]
        );
        // Wiping the bar is no line, and the error after it starts its own.
        let mut seen = Vec::new();
        for_each_lossy_line(&b"Building [=> ] 1/3\r        \rerror: x\n"[..], |line| {
            seen.push(line)
        })
        .unwrap();
        assert_eq!(seen, ["Building [=> ] 1/3", "error: x"]);

        let failing = [
            Ok(b"first line\n" as &[u8]),
            Err(std::io::Error::other("pipe broke")),
        ];
        let mut seen = Vec::new();
        let err = for_each_lossy_line(
            BufReader::new(FlakyReader {
                chunks: &failing,
                index: 0,
            }),
            |line| seen.push(line),
        )
        .unwrap_err();
        assert_eq!(seen, vec!["first line"]);
        assert_eq!(err.kind(), std::io::ErrorKind::Other);
    }

    #[cfg(unix)]
    #[test]
    fn native_build_keeps_diagnostics_after_non_utf8_stderr() {
        let _guard = super::super::tests::scratch_state();
        super::super::clear_log().unwrap();
        let mut cmd = std::process::Command::new("sh");
        cmd.args([
            "-c",
            "printf 'garbled \\377\\376 line\\r\\n   Compiling foo v0.1.0\\nerror[E0425]: cannot find value `x`\\nwarning: unterminated tail' >&2; exit 101",
        ]);
        let mut streamed = Vec::new();
        let err = super::super::run(cmd, "Compiling the game", |line| {
            streamed.push(line.to_owned())
        })
        .unwrap_err();
        assert_eq!(
            streamed,
            vec![
                "garbled \u{FFFD}\u{FFFD} line",
                "   Compiling foo v0.1.0",
                "error[E0425]: cannot find value `x`",
                "warning: unterminated tail",
            ]
        );
        assert!(err.contains("101"), "{err}");
        assert!(err.contains("error[E0425]: cannot find value `x`"), "{err}");
        assert!(err.contains("warning: unterminated tail"), "{err}");
        let log = std::fs::read_to_string(super::super::log_path()).unwrap();
        assert!(log.contains("garbled \u{FFFD}\u{FFFD} line"), "{log}");
        assert!(log.contains("   Compiling foo v0.1.0"), "{log}");
        assert!(log.contains("error[E0425]: cannot find value `x`"), "{log}");
        assert!(log.contains("warning: unterminated tail"), "{log}");
    }
}
