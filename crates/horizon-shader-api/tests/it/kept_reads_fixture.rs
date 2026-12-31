use horizon_shader_api::{MANIFEST, Manifest, Pack};

const HEAD: &str = "schema = 1\nid = \"p\"\nname = \"P\"\nversion = \"1\"\napi = \"0.2\"\n";
/// A fixed texture and a buffer, both written by a `[[before_world]]` pass.
pub(super) const KEPT: &str = "[[resource]]\nname = \"tex\"\nformat = \"r32float\"\nsize = [4, 4]\nkeep = \"view\"\n\
                    [[resource]]\nname = \"buf\"\nbuffer = 64\nelement = \"u32\"\nkeep = \"view\"\n";
pub(super) const WORLD: &str = "[[before_world]]\nfile = \"w.wgsl\"\ndispatch = [4, 4, 1]\nworkgroup = [4, 4, 1]\n\
                     writes = [\"tex\", \"buf\"]\n";
pub(super) const WRITE: &str = "fn compute(input: ComputeInput) {\n    if input.in_bounds {\n        \
                     textureStore(tex, vec2<i32>(input.cell.xy), vec4<f32>(1.0));\n        \
                     buf[input.cell.x] = 1u;\n    }\n}\n";
pub(super) const ALL: &str = "reads = [\"tex\", \"tex_previous\", \"buf\"]\n";

pub(super) fn parse(extra: &str) -> Result<Manifest, String> {
    Manifest::parse(&format!("{HEAD}{extra}"))
}

pub(super) fn refused(extra: &str, needle: &str) {
    let e = parse(extra).expect_err(extra);
    assert!(e.contains(needle), "{needle:?} not in {e:?}");
}

pub(super) fn pack(manifest: &str, files: &[(&str, &str)]) -> Pack {
    let mut all: std::collections::BTreeMap<String, Vec<u8>> = files
        .iter()
        .map(|(n, t)| ((*n).to_owned(), t.as_bytes().to_vec()))
        .collect();
    all.insert(MANIFEST.into(), format!("{HEAD}{manifest}").into_bytes());
    Pack::from_files(all).unwrap()
}
