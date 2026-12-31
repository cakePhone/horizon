use horizon_client::{
    biome::Biomes,
    chunk::{BIOME_STRATEGY, Chunk, block_strategy},
};
use horizon_core::{nbt::Tag, paletted::PalettedContainer};
use horizon_world::{DATA_VERSION, registry::BlockRegistry};
use std::{path::Path, sync::Arc};

pub(super) type Error = Box<dyn std::error::Error>;

const STATES: [&str; 6] = [
    "minecraft:air",
    "minecraft:stone",
    "minecraft:dirt",
    "minecraft:grass_block",
    "minecraft:sand",
    "minecraft:water",
];

/// Deterministic hash of a cell coordinate.
pub(super) fn cell_hash(x: i32, y: i32, z: i32, salt: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ (z as u32).wrapping_mul(0x27D4_EB2D)
        ^ salt.wrapping_mul(0x1656_67B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ h >> 12
}

/// Deterministic terrain in the first eight sections (y -64..64).
pub(super) fn terrain_chunk(x: i32, z: i32) -> Chunk {
    let mut chunk = Chunk::empty(x, z);
    chunk.lit = true;
    for (si, section) in chunk.sections.iter_mut().enumerate().take(8) {
        let base_y = -64 + si as i32 * 16;
        let mut blocks = [1u32; 4096];
        for (i, block) in blocks.iter_mut().enumerate() {
            let (lx, ly, lz) = (i & 15, base_y + (i >> 8) as i32, (i >> 4 & 15) as i32);
            let (wx, wz) = (x * 16 + lx as i32, z * 16 + lz);
            let surface = 8 + (cell_hash(wx, 0, wz, 7) % 24) as i32;
            *block = match ly {
                _ if ly < surface - 3 => 1 + cell_hash(wx, ly, wz, 1) % 2,
                _ if ly < surface => 2,
                _ if ly == surface => 3 + cell_hash(wx, ly, wz, 3) % 3,
                _ if ly <= surface + 2 => 5,
                _ => 0,
            };
        }
        let section = Arc::make_mut(section);
        section.blocks = PalettedContainer::from_values(block_strategy(), &blocks);
        section.biomes = PalettedContainer::from_values(BIOME_STRATEGY, &vec![0u32; 64]);
    }
    chunk
}

pub(super) fn fixture_registry() -> Result<&'static BlockRegistry, Error> {
    let registry = BlockRegistry::from_nbt(&Tag::compound([
        ("DataVersion", Tag::Int(DATA_VERSION)),
        (
            "states",
            Tag::List(
                STATES
                    .iter()
                    .map(|&name| Tag::String(name.into()))
                    .collect(),
            ),
        ),
        (
            "defaults",
            Tag::compound(
                STATES
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| (name, Tag::Int(i as i32))),
            ),
        ),
    ]))?;
    Ok(Box::leak(Box::new(registry)))
}

/// Synthetic biomes (one biome, id 0), built under `dir` and removed again:
/// no prepared game resources needed beyond what `Biomes::load` reads here.
pub(super) fn fixture_biomes(dir: &Path) -> Result<Arc<Biomes>, Error> {
    let textures = dir.join("assets/minecraft/textures/colormap");
    let biomes = dir.join("data/minecraft/worldgen/biome");
    std::fs::create_dir_all(&textures)?;
    std::fs::create_dir_all(&biomes)?;
    for name in ["grass", "foliage", "dry_foliage"] {
        let mut encoder = png::Encoder::new(
            std::fs::File::create(textures.join(format!("{name}.png")))?,
            1,
            1,
        );
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header()?.write_image_data(&[0, 128, 0])?;
    }
    std::fs::write(biomes.join("plains.json"), b"{}")?;
    let loaded = Biomes::load(&horizon_assets::resource_source::ResourceRoot::directory(
        dir.to_path_buf(),
    ));
    std::fs::remove_dir_all(dir)?;
    Ok(Arc::new(loaded?))
}

pub(super) fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let high = values.len() / 2;
    if values.len().is_multiple_of(2) {
        values[high - 1].midpoint(values[high])
    } else {
        values[high]
    }
}

fn fnv(h: &mut u64, value: u64) {
    *h ^= value;
    *h = h.wrapping_mul(0x0000_0100_0000_01B3);
}

/// FNV-1a over every block, biome and light cell of `chunks`, in order.
pub(super) fn hash_chunks(chunks: &[Chunk]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for chunk in chunks {
        fnv(&mut h, chunk.x as u32 as u64);
        fnv(&mut h, (chunk.z as u32 as u64) << 32);
        for section in &chunk.sections {
            for i in 0..4096 {
                fnv(
                    &mut h,
                    section.blocks.get(i) as u64 | ((section.light.get(i) as u64) << 32),
                );
            }
            for i in 0..64 {
                fnv(&mut h, section.biomes.get(i) as u64);
            }
        }
    }
    h
}
