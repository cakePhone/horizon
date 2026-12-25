//! Deterministic before/after benchmark for the daily aggregate summaries.
//!
//! Builds one synthetic SQLite fixture through the real [`Store`] path, then times
//! [`Store::aggregate`] (the daily summary tables) against the previous raw-row aggregate
//! (`raw_aggregate`, the same queries the server ran over `perf` and `systems` before the daily
//! breakdown and slow-frame tables), checks the two produce the same `breakdowns` and
//! `slow_frames`, and prints SHA-256 hashes of those two JSON fields so runs can be compared.
//!
//! Run from the repository root:
//!
//! ```sh
//! cargo run --release --manifest-path crates/horizon-telemetry-server/Cargo.toml \
//!   --example aggregate_bench -- target/aggregate_bench.sqlite3 --overwrite
//! ```
//!
//! Optional arguments after the path: `sessions` (20 000), `installs` (500), `days` (30), `k` (5),
//! iterations (30). Existing database files are refused unless `--overwrite` is passed. The
//! fixture spans 30 days from day 20 750, 12 machines and 3 versions, with slow frames; it is
//! deterministic and has no randomness or clock input.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};
use std::{env, fs};

use horizon_telemetry::batch::Batch;
use horizon_telemetry::payload::{
    BUCKET_EDGES_MS, Item, Payload, Perf, Settings, SlowFrames, Source, Summary, System,
};
use horizon_telemetry_server::classes;
use horizon_telemetry_server::store::{Extra, Store, unpack};
use horizon_telemetry_server::summary::MIN_INSTALLS;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const BASE_DAY: u32 = 20_750;
const BUCKETS: usize = BUCKET_EDGES_MS.len() + 1;
const VERSIONS: [&str; 3] = ["v2026.10.16", "v2026.10.15", "v2026.10.14"];
const SPANS: [&str; 8] = [
    "renderer/r_uploads",
    "renderer/r_meshes",
    "renderer/r_terrain",
    "chunk/gen",
    "chunk/mesh",
    "tick/tick_mobs",
    "tick/tick_blocks",
    "tick/tick_entities",
];
const DISTANCES: [u8; 4] = [8, 12, 16, 24];

fn install_id(n: u32) -> String {
    format!("{n:032x}")
}

fn system(i: u32) -> System {
    let (os, ram_gb, gpu_kind, vram_mb, storage, gpu) = match i % 12 {
        0 => (
            "linux",
            32,
            "discrete",
            16376,
            "nvme",
            "NVIDIA GeForce RTX 4080",
        ),
        1 => (
            "linux",
            32,
            "discrete",
            8192,
            "nvme",
            "NVIDIA GeForce RTX 4070",
        ),
        2 => (
            "linux",
            64,
            "discrete",
            24576,
            "nvme",
            "NVIDIA GeForce RTX 4090",
        ),
        3 => (
            "windows",
            16,
            "discrete",
            8192,
            "ssd",
            "AMD Radeon RX 7800 XT",
        ),
        4 => (
            "windows",
            32,
            "discrete",
            24576,
            "nvme",
            "Intel(R) Arc A770",
        ),
        5 => (
            "windows",
            16,
            "discrete",
            8192,
            "hdd",
            "NVIDIA GeForce GTX 1660",
        ),
        6 => ("macos", 16, "integrated", 0, "ssd", "Apple M4 Pro"),
        7 => ("macos", 32, "integrated", 0, "nvme", "Apple M4 Max"),
        8 => (
            "windows",
            64,
            "discrete",
            16376,
            "nvme",
            "NVIDIA GeForce RTX 4080",
        ),
        9 => ("linux", 16, "discrete", 8192, "hdd", "AMD Radeon RX 7600"),
        10 => (
            "windows",
            16,
            "discrete",
            4096,
            "ssd",
            "NVIDIA GeForce GTX 1650",
        ),
        _ => (
            "linux",
            64,
            "discrete",
            24576,
            "ssd",
            "NVIDIA GeForce RTX 4090",
        ),
    };
    System {
        os: os.into(),
        os_version: format!("os-{i}"),
        arch: "x86_64".into(),
        cpu: format!("cpu-{i}"),
        threads: 16,
        ram_gb,
        gpu: gpu.into(),
        driver: format!("driver-{i}"),
        backend: "Vulkan".into(),
        gpu_kind: gpu_kind.into(),
        vram_mb,
        storage: storage.into(),
        ..System::default()
    }
}

fn slow_frames(n: u32) -> Vec<SlowFrames> {
    let mut out = Vec::new();
    if n % 3 != 2 {
        let span = SPANS[(n as usize / 3) % SPANS.len()];
        out.push(SlowFrames {
            span: span.into(),
            frames: 1 + n % 7,
            frame_max_ms: 260.0 + (n % 17) as f32 * 25.0,
            span_max_ms: 120.0 + (n % 11) as f32 * 15.0,
        });
    }
    if n.is_multiple_of(5) {
        let span = SPANS[(n as usize + 3) % SPANS.len()];
        if out.iter().all(|s| s.span != span) {
            out.push(SlowFrames {
                span: span.into(),
                frames: 1 + n % 3,
                frame_max_ms: 250.0 + (n % 7) as f32 * 40.0,
                span_max_ms: 110.0 + (n % 5) as f32 * 20.0,
            });
        }
    }
    out
}

fn session(n: u32, install: u32, day: u32) -> Item {
    let version = VERSIONS[((install + day) % VERSIONS.len() as u32) as usize];
    let buckets: Vec<u32> = (0..BUCKETS)
        .map(|b| (1 + (n as usize * (b + 7) + b * 3) % 900) as u32)
        .collect();
    let count: u64 = buckets.iter().map(|n| u64::from(*n)).sum();
    let p50 = 7.0 + ((n * 17) % 40) as f32 / 10.0;
    let p99 = p50 + 10.0 + ((n * 13) % 50) as f32 / 10.0;
    Item::new(
        Source::Game,
        version,
        Payload::Perf(Perf {
            system: system(install),
            settings: Settings {
                render_distance: DISTANCES[(install as usize) % DISTANCES.len()],
                ..Settings::default()
            },
            seconds: 600 + (n % 31) * 60,
            frames: Summary {
                count,
                p50_ms: p50,
                p95_ms: p99 - 2.0,
                p99_ms: p99,
                max_ms: p99 + 10.0 + (n % 5) as f32,
                buckets,
            },
            slow_frames: slow_frames(n),
            ..Perf::default()
        }),
    )
}

fn fixture(sessions: u32, installs: u32, days: u32) -> BTreeMap<(u32, u32), Vec<Item>> {
    let mut batches: BTreeMap<(u32, u32), Vec<Item>> = BTreeMap::new();
    for n in 0..sessions {
        let install = n % installs;
        let round = n / installs;
        let day = BASE_DAY + round % days;
        batches
            .entry((day, install))
            .or_default()
            .push(session(n, install, day));
    }
    batches
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();
    times[times.len() / 2]
}

fn sha256(value: &Value) -> String {
    let bytes = serde_json::to_vec(value).expect("serialize JSON");
    let digest = Sha256::digest(&bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// The pre-daily-table aggregate: groups from `perf_daily` and crashes from `reports`, but
/// `breakdowns` and `slow_frames` scanned raw `perf` rows.
fn raw_aggregate(conn: &Connection, from: u32, to: u32, k: u64) -> rusqlite::Result<Value> {
    #[derive(Default)]
    struct Totals {
        sessions: u64,
        install_days: u64,
        seconds: u64,
        buckets: [u64; BUCKETS],
        p50_sum: f64,
        p99_sum: f64,
    }
    let mut groups: HashMap<(String, String, String, u8), Totals> = HashMap::new();
    {
        let mut q = conn.prepare(
            "SELECT version, os, gpu_vendor, render_distance, sessions, installs, seconds, buckets,
             p50_sum, p99_sum FROM perf_daily WHERE day BETWEEN ?1 AND ?2",
        )?;
        let mut rows = q.query([from, to])?;
        while let Some(r) = rows.next()? {
            let g = groups
                .entry((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                .or_default();
            g.sessions += r.get::<_, u64>(4)?;
            g.install_days += r.get::<_, u64>(5)?;
            g.seconds += r.get::<_, u64>(6)?;
            let buckets: Vec<u64> =
                serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or_default();
            for (sum, n) in g.buckets.iter_mut().zip(buckets) {
                *sum += n;
            }
            g.p50_sum += r.get::<_, f64>(8)?;
            g.p99_sum += r.get::<_, f64>(9)?;
        }
    }
    let (mut sessions, mut hours) = (0, 0.0);
    let mut out: Vec<Value> = groups
        .into_iter()
        .filter(|(_, g)| g.install_days >= k)
        .map(|((version, os, vendor, distance), g)| {
            sessions += g.sessions;
            hours += g.seconds as f64 / 3600.0;
            let avg = |sum: f64| (sum / g.sessions as f64 * 10.0).round() / 10.0;
            json!({
                "version": version, "os": os, "gpu_vendor": vendor, "render_distance": distance,
                "sessions": g.sessions, "install_days": g.install_days,
                "hours": (g.seconds as f64 / 360.0).round() / 10.0,
                "frame_buckets": g.buckets.to_vec(), "p50_ms": avg(g.p50_sum), "p99_ms": avg(g.p99_sum),
            })
        })
        .collect();
    out.sort_by(|a, b| b["sessions"].as_u64().cmp(&a["sessions"].as_u64()));
    let crashes: Vec<Value> = {
        let mut q = conn.prepare(
            "SELECT version, count(*) FROM reports WHERE kind = 1 AND day BETWEEN ?1 AND ?2
             GROUP BY version ORDER BY 2 DESC LIMIT 20",
        )?;
        q.query_map(params![from, to], |r| {
            Ok(json!({ "version": r.get::<_, String>(0)?, "crashes": r.get::<_, u64>(1)? }))
        })?
        .collect::<Result<_, _>>()?
    };
    Ok(json!({
        "from_day": from, "to_day": to, "min_install_days": k,
        "bucket_edges_ms": BUCKET_EDGES_MS.map(|e| (f64::from(e) * 10.0).round() / 10.0),
        "totals": { "sessions": sessions, "hours": (hours * 10.0).round() / 10.0 },
        "groups": out, "crashes_by_version": crashes,
        "breakdowns": raw_breakdowns(conn, from, to)?,
        "slow_frames": raw_slow_frames(conn, from, to, k)?,
    }))
}

fn raw_breakdowns(conn: &Connection, from: u32, to: u32) -> rusqlite::Result<Value> {
    #[derive(Default)]
    struct Cell {
        installs: HashSet<Vec<u8>>,
        sessions: u64,
        seconds: u64,
        p50_sum: f64,
        p99_sum: f64,
    }
    let mut cells: [HashMap<&'static str, Cell>; 5] = Default::default();
    let mut q = conn.prepare(
        "SELECT perf.install, perf.seconds, perf.frames, systems.os, systems.ram_gb, systems.extra
         FROM perf JOIN systems ON systems.id = perf.system WHERE perf.day BETWEEN ?1 AND ?2",
    )?;
    let mut rows = q.query([from, to])?;
    while let Some(r) = rows.next()? {
        let Some(frames) = unpack(&r.get::<_, Vec<u8>>(2)?) else {
            continue;
        };
        let extra: Extra = serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default();
        let system = System {
            os: r.get(3)?,
            ram_gb: r.get(4)?,
            gpu_kind: extra.gpu_kind,
            vram_mb: extra.vram_mb,
            storage: extra.storage,
            ..System::default()
        };
        let install: Vec<u8> = r.get(0)?;
        let seconds: u64 = r.get(1)?;
        for (dim, class) in classes::of_system(&system).into_iter().enumerate() {
            let Some(class) = class else { continue };
            let c = cells[dim].entry(class).or_default();
            c.installs.insert(install.clone());
            c.sessions += 1;
            c.seconds += seconds;
            c.p50_sum += f64::from(frames.p50_ms);
            c.p99_sum += f64::from(frames.p99_ms);
        }
    }
    let mut out = serde_json::Map::new();
    for (dim, by_class) in classes::DIMENSIONS.iter().zip(cells) {
        let mut list: Vec<(&str, Cell)> = by_class
            .into_iter()
            .filter(|(_, c)| c.installs.len() >= MIN_INSTALLS)
            .collect();
        list.sort_by(|a, b| {
            b.1.installs
                .len()
                .cmp(&a.1.installs.len())
                .then(a.0.cmp(b.0))
        });
        if list.is_empty() {
            continue;
        }
        let avg = |sum: f64, n: u64| (sum / n as f64 * 10.0).round() / 10.0;
        out.insert(
            dim.to_string(),
            list.into_iter()
                .map(|(class, c)| {
                    json!({
                        "class": class, "installs": c.installs.len(), "sessions": c.sessions,
                        "hours": (c.seconds as f64 / 360.0).round() / 10.0,
                        "p50_ms": avg(c.p50_sum, c.sessions), "p99_ms": avg(c.p99_sum, c.sessions),
                    })
                })
                .collect(),
        );
    }
    Ok(Value::Object(out))
}

fn raw_slow_frames(conn: &Connection, from: u32, to: u32, k: u64) -> rusqlite::Result<Value> {
    #[derive(Default)]
    struct Step {
        frames: u64,
        sessions: u64,
        installs: HashSet<Vec<u8>>,
        frame_max_ms: f32,
        span_max_ms: f32,
    }
    let mut steps: HashMap<(String, String), Step> = HashMap::new();
    let mut q = conn.prepare(
        "SELECT install, version, slow_frames FROM perf
         WHERE day BETWEEN ?1 AND ?2 AND slow_frames IS NOT NULL",
    )?;
    let mut rows = q.query([from, to])?;
    while let Some(r) = rows.next()? {
        let install: Vec<u8> = r.get(0)?;
        let version: String = r.get(1)?;
        let list: Vec<SlowFrames> =
            serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default();
        for entry in list {
            let step = steps.entry((version.clone(), entry.span)).or_default();
            step.frames += u64::from(entry.frames);
            step.sessions += 1;
            step.installs.insert(install.clone());
            step.frame_max_ms = step.frame_max_ms.max(entry.frame_max_ms);
            step.span_max_ms = step.span_max_ms.max(entry.span_max_ms);
        }
    }
    let mut out: Vec<((String, String), Step)> = steps
        .into_iter()
        .filter(|(_, s)| s.installs.len() as u64 >= k)
        .collect();
    out.sort_by(|a, b| b.1.frames.cmp(&a.1.frames).then(a.0.cmp(&b.0)));
    let round = |ms: f32| (f64::from(ms) * 10.0).round() / 10.0;
    Ok(Value::Array(
        out.into_iter()
            .map(|((version, span), s)| {
                json!({
                    "version": version, "span": span, "frames": s.frames, "sessions": s.sessions,
                    "installs": s.installs.len(), "frame_max_ms": round(s.frame_max_ms),
                    "span_max_ms": round(s.span_max_ms),
                })
            })
            .collect(),
    ))
}

fn usage() -> ! {
    eprintln!(
        "usage: aggregate_bench <db-path> [sessions=20000] [installs=500] [days=30] [k=5] [iterations=30] [--overwrite]"
    );
    std::process::exit(2);
}

fn main() {
    let mut overwrite = false;
    let args: Vec<String> = env::args()
        .skip(1)
        .filter(|arg| {
            if arg == "--overwrite" {
                overwrite = true;
                false
            } else {
                true
            }
        })
        .collect();
    if args.is_empty() || args.len() > 6 {
        usage();
    }
    let path = &args[0];
    let parse = |i: usize, default: u32| -> u32 {
        args.get(i)
            .map_or(default, |a| a.parse().unwrap_or_else(|_| usage()))
    };
    let sessions = parse(1, 20_000);
    let installs = parse(2, 500);
    let days = parse(3, 30);
    let k = u64::from(parse(4, 5));
    let iterations = parse(5, 30);
    assert!(installs > 0 && days > 0 && iterations > 0, "nonzero sizes");

    let suffixes = ["", "-wal", "-shm"];
    if !overwrite
        && suffixes
            .iter()
            .any(|suffix| std::path::Path::new(&format!("{path}{suffix}")).exists())
    {
        eprintln!("refusing to overwrite existing database {path}; pass --overwrite to replace it");
        std::process::exit(2);
    }
    if let Some(parent) = std::path::Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).expect("create db directory");
    }
    for suffix in suffixes {
        let _ = fs::remove_file(format!("{path}{suffix}"));
    }
    let mut store = Store::open(path).expect("open store");
    let batches = fixture(sessions, installs, days);
    for ((day, install), items) in batches {
        let batch = Batch::new(&install_id(install), items);
        store.insert(&batch, day).expect("insert fixture");
    }
    store.rebuild_dirty().expect("rebuild fixture totals");
    let from = BASE_DAY;
    let to = BASE_DAY + days - 1;

    let daily = store.aggregate(from, to, k).expect("daily aggregate");
    let conn = Connection::open(path).expect("open raw reader");
    let raw = raw_aggregate(&conn, from, to, k).expect("raw aggregate");
    let breakdowns_match = daily["breakdowns"] == raw["breakdowns"];
    let slow_match = daily["slow_frames"] == raw["slow_frames"];
    assert!(breakdowns_match, "daily breakdowns differ from raw");
    assert!(slow_match, "daily slow_frames differ from raw");

    let mut daily_times = Vec::with_capacity(iterations as usize);
    let mut raw_times = Vec::with_capacity(iterations as usize);
    for _ in 0..iterations {
        let start = Instant::now();
        let out = store.aggregate(from, to, k).expect("daily aggregate");
        daily_times.push(start.elapsed());
        assert_eq!(out["breakdowns"], daily["breakdowns"]);
        let start = Instant::now();
        let _ = raw_aggregate(&conn, from, to, k).expect("raw aggregate");
        raw_times.push(start.elapsed());
    }
    let daily_median = median(daily_times);
    let raw_median = median(raw_times);
    let speedup = raw_median.as_secs_f64() / daily_median.as_secs_f64();

    println!(
        "fixture: sessions={sessions} installs={installs} days={days} k={k} iterations={iterations}"
    );
    println!(
        "aggregate_median_ms: daily={:.3} raw={:.3} speedup={:.2}x",
        daily_median.as_secs_f64() * 1000.0,
        raw_median.as_secs_f64() * 1000.0,
        speedup
    );
    println!("breakdowns_sha256: {}", sha256(&daily["breakdowns"]));
    println!("slow_frames_sha256: {}", sha256(&daily["slow_frames"]));
    println!("match_raw: breakdowns={breakdowns_match} slow_frames={slow_match}");
}
