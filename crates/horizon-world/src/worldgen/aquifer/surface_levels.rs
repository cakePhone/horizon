//! The preliminary surface levels a generator's chunks share: each aquifer asks for columns well
//! outside its own chunk, so without this a column's surface search runs once for every chunk
//! near it. A level depends on the generator and the column alone (for a chunk that neither
//! blends nor carries world fields), so whichever chunk computed it, it is the same.

use std::sync::atomic::{AtomicU64, Ordering};

/// Direct-mapped: a column overwrites whatever last shared its slot.
const BITS: u32 = 16;

pub struct SurfaceLevels(Box<[AtomicU64]>);

impl std::fmt::Debug for SurfaceLevels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SurfaceLevels")
    }
}

impl Default for SurfaceLevels {
    fn default() -> Self {
        Self((0..1 << BITS).map(|_| AtomicU64::new(0)).collect())
    }
}

/// The quarter column in 48 bits, or nothing past them (beyond the world border).
fn column(qx: i32, qz: i32) -> Option<u64> {
    let fits = |v: i32| (-(1 << 23)..1 << 23).contains(&v);
    (fits(qx) && fits(qz))
        .then(|| (u64::from(qx as u32 & 0xff_ffff) << 24) | u64::from(qz as u32 & 0xff_ffff))
}

fn slot(column: u64) -> usize {
    (column.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (64 - BITS)) as usize
}

impl SurfaceLevels {
    pub fn get(&self, qx: i32, qz: i32) -> Option<i32> {
        let column = column(qx, qz)?;
        // One word holds the column and its level, so it needs no ordering.
        let entry = self.0[slot(column)].load(Ordering::Relaxed);
        (entry & 0xffff != 0 && entry >> 16 == column)
            .then(|| i32::from((entry as u16 ^ 0x8000) as i16))
    }

    pub fn insert(&self, qx: i32, qz: i32, level: i32) {
        let (Some(column), Ok(level)) = (column(qx, qz), i16::try_from(level)) else {
            return;
        };
        // 0 marks an empty slot, so `i16::MIN` is never kept.
        let stored = level as u16 ^ 0x8000;
        if stored != 0 {
            self.0[slot(column)].store(column << 16 | u64::from(stored), Ordering::Relaxed);
        }
    }

    pub fn clear(&self) {
        for slot in &self.0 {
            slot.store(0, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_only_the_level_stored_for_that_column() {
        let levels = SurfaceLevels::default();
        for (qx, qz, level) in [(0, 0, 0), (-1, 7, -32512), (7_500_000, -7_500_000, 320)] {
            assert_eq!(levels.get(qx, qz), None);
            levels.insert(qx, qz, level);
            assert_eq!(levels.get(qx, qz), Some(level));
            assert_eq!(levels.get(qz.wrapping_add(1), qx), None);
        }
        levels.insert(1 << 23, 0, 64);
        levels.insert(3, 3, i32::from(i16::MIN));
        levels.insert(4, 4, 70_000);
        assert_eq!(levels.get(1 << 23, 0), None);
        assert_eq!(levels.get(3, 3), None);
        assert_eq!(levels.get(4, 4), None);
        levels.clear();
        assert_eq!(levels.get(0, 0), None);
    }
}
