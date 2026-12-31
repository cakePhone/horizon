//! Deterministic `SaveDir` compression-pool benchmark:
//! `cargo run --profile fast -p horizon-client-lib --example compression_pool_bench -- --repeats 5`
//!
//! Exercises the real `SaveDir` path (`save_later` -> writer thread ->
//! `compression_pool` -> region write -> `flush`) with deterministic synthetic
//! chunks, then reloads every chunk via `SaveDir::load` and hashes its blocks,
//! biomes, and light as an end-state oracle.
extern crate horizon_client_lib as horizon_client;
use horizon_client::{
    chunk::{Chunk, LevelShape},
    save::SaveDir,
};
use std::{
    hint::black_box,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

#[path = "support/save_bench.rs"]
mod save_bench;
use save_bench::{
    Error, cell_hash, fixture_biomes, fixture_registry, hash_chunks, median, terrain_chunk,
};

fn light_chunk(x: i32, z: i32) -> Chunk {
    let mut chunk = Chunk::empty(x, z);
    chunk.lit = true;
    chunk.set(0, 0, 0, 1 + (cell_hash(x, 0, z, 11) % 5));
    chunk
}

fn stats(samples: &[f64]) -> (f64, f64) {
    let mut scratch = samples.to_vec();
    let med = median(&mut scratch);
    for (dev, &sample) in scratch.iter_mut().zip(samples) {
        *dev = (sample - med).abs();
    }
    let mad = median(&mut scratch);
    (med, mad)
}

struct Args {
    json: bool,
    repeats: usize,
    chunks: usize,
    scratch: PathBuf,
}

fn parse_args() -> Result<Args, Error> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut json = false;
    let mut repeats = 7usize;
    let mut chunks = 512usize;
    let mut scratch: Option<PathBuf> = None;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--json" => json = true,
            "--repeats" | "--chunks" | "--scratch" => {
                let value = argv
                    .get(i + 1)
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| format!("{} needs a value", argv[i]))?;
                i += 1;
                match argv[i - 1].as_str() {
                    "--repeats" => repeats = value.parse()?,
                    "--chunks" => chunks = value.parse()?,
                    _ => scratch = Some(PathBuf::from(value)),
                }
            }
            other => return Err(format!("unknown argument {other}").into()),
        }
        i += 1;
    }
    if repeats == 0 || chunks == 0 {
        return Err("--repeats and --chunks must be >= 1".into());
    }
    Ok(Args {
        json,
        repeats,
        chunks,
        scratch: scratch.unwrap_or_else(std::env::temp_dir),
    })
}

fn main() -> Result<(), Error> {
    let args = parse_args()?;
    let root = args.scratch.join(format!(
        "horizon-compression-pool-bench-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root)?;
    let res = run(&args, &root);
    let _ = std::fs::remove_dir_all(&root);
    res
}

fn run(args: &Args, root: &Path) -> Result<(), Error> {
    let registry = fixture_registry()?;
    let biomes = fixture_biomes(&root.join("biome-fixture"))?;

    let keys: Vec<(i32, i32)> = (0..args.chunks)
        .map(|i| ((i % 32) as i32, (i / 32) as i32))
        .collect();
    let light_batch: Vec<Arc<Chunk>> = keys
        .iter()
        .map(|&(x, z)| Arc::new(light_chunk(x, z)))
        .collect();
    let terrain_batch: Vec<Arc<Chunk>> = keys
        .iter()
        .map(|&(x, z)| Arc::new(terrain_chunk(x, z)))
        .collect();

    let save = SaveDir::new(root.join("world"), LevelShape::OVERWORLD);
    let mut light_samples = Vec::with_capacity(args.repeats);
    let mut terrain_samples = Vec::with_capacity(args.repeats);

    // Warmup repeat 0 is untimed.
    for repeat in 0..=args.repeats {
        let t0 = Instant::now();
        save.save_later(&light_batch, registry, &biomes)?;
        save.flush()?;
        let light_ms = t0.elapsed().as_secs_f64() * 1e3;

        let t1 = Instant::now();
        save.save_later(&terrain_batch, registry, &biomes)?;
        save.flush()?;
        let terrain_ms = t1.elapsed().as_secs_f64() * 1e3;

        if repeat > 0 {
            light_samples.push(light_ms);
            terrain_samples.push(terrain_ms);
        }
    }

    // Reload every saved terrain chunk and verify exact hash against input.
    let reloaded: Vec<Chunk> = keys
        .iter()
        .map(|&(x, z)| {
            save.load(x, z, registry, &biomes)
                .ok_or_else(|| format!("missing reloaded chunk ({x}, {z})"))
        })
        .collect::<Result<_, _>>()?;
    let expected_chunks: Vec<Chunk> = terrain_batch.iter().map(|c| (**c).clone()).collect();
    let got_hash = black_box(hash_chunks(&reloaded));
    let expected_hash = hash_chunks(&expected_chunks);
    if got_hash != expected_hash {
        return Err(format!(
            "reloaded chunk hash mismatch: got {got_hash:#018x}, expected {expected_hash:#018x}"
        )
        .into());
    }

    let (light_med, light_mad) = stats(&light_samples);
    let (terrain_med, terrain_mad) = stats(&terrain_samples);
    if args.json {
        println!(
            "{}",
            serde_json::json!({
                "chunks": args.chunks,
                "repeats": args.repeats,
                "output_hash": format!("{got_hash:#018x}"),
                "light_flush_ms": { "median": light_med, "mad": light_mad, "samples": light_samples },
                "terrain_flush_ms": { "median": terrain_med, "mad": terrain_mad, "samples": terrain_samples },
            })
        );
    } else {
        println!(
            "compression_pool_bench (chunks={}, repeats={}, hash={got_hash:#018x})",
            args.chunks, args.repeats
        );
        println!("  light_flush:   median={light_med:.2} ms (MAD={light_mad:.2} ms)");
        println!("  terrain_flush: median={terrain_med:.2} ms (MAD={terrain_mad:.2} ms)");
    }
    Ok(())
}
