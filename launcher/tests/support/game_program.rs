//! A marked program header for recognition tests, not a runnable game executable.

pub(crate) fn program(body: &[u8]) -> Vec<u8> {
    let header = if cfg!(windows) {
        b"MZ".to_vec()
    } else if cfg!(target_os = "macos") {
        vec![0xcf, 0xfa, 0xed, 0xfe]
    } else if cfg!(target_os = "linux") {
        // ELF64, little endian, current ELF version, executable, native machine.
        let mut header = vec![0; 64];
        header[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        header[16..18].copy_from_slice(&2u16.to_le_bytes());
        let machine = if cfg!(target_arch = "aarch64") {
            183u16
        } else {
            62u16
        };
        header[18..20].copy_from_slice(&machine.to_le_bytes());
        header[20..24].copy_from_slice(&1u32.to_le_bytes());
        header[52..54].copy_from_slice(&64u16.to_le_bytes());
        header
    } else {
        b"\x7fELF".to_vec()
    };
    [
        header.as_slice(),
        body,
        &horizon_platform::mod_package::game_identity::MARK[..],
    ]
    .concat()
}
