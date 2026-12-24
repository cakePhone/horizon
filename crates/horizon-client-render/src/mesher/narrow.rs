//! The narrow form of a section's compact layout (`packed`): a cube face's record takes 12
//! bytes, two to an arena slot, with its sprite and its grey levels in palettes of the mesh.
//! terrain.wgsl's `narrow_record` gives back the 24-byte record, so every pass decodes it as
//! before. Used while nothing reads per-slot side data (shader packs, looks, the visibility
//! buffer).
//!
//! The range holds, in slots: the records in mesh order; the palettes; the 24-byte records of
//! the quads a narrow one does not fit (RECT, box, full and alpha-coded ones); then the wide
//! layout's vertices and box second slots. A record's three words:
//!
//! - word 0: corner 0's and corner 1's light (12 bits each) and the material's index;
//! - word 1: corners 2 and 3's light, and the grey entry's low 8 bits;
//! - word 2: the face (18 bits, as a cube face's word 5), the grey entry's high 3, the
//!   palette's distance, and `INDIRECT`.
//!
//! An indirect record's word 0 is instead the slots from its own to the quad's 24-byte record.
//!
//! The palette's base slot is the record's slot rounded down to 4, plus 4 times the distance.
//! Grey entries (a word of four grey levels) go up from it; materials (tint with alpha, UV
//! word, layer) go down from it, material `m` three words at `3 * (m + 1)` below. A range
//! starts on a multiple of `arena::GRAIN` slots, so the rounding stays inside it.
use super::packed::{BOX, FULL, RECT};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether meshes sorted from now on get the narrow form: set by the renderer.
static NARROW: AtomicBool = AtomicBool::new(false);

pub fn narrow_quads(on: bool) {
    NARROW.store(on, Ordering::Relaxed);
}

pub fn narrowing() -> bool {
    NARROW.load(Ordering::Relaxed)
}

/// Word 2's bit of a record that points at a 24-byte one.
pub const INDIRECT: u32 = 1 << 31;
/// The draws' base vertex of a narrow mesh: `NARROW_BASE + 4 * r + corner` is a corner of the
/// quad whose record is the `r`th of the page's 12-byte ones (`2 * slot` on).
pub const NARROW_BASE: u32 = 1 << 30;
const MATERIALS: usize = 1 << 8;
const GRAYS: usize = 1 << 11;
const DISTANCES: usize = 1 << 10;

/// An open-addressing set of palette entries, in the order first seen.
pub(super) struct Palette<const W: usize, const N: usize> {
    entries: Vec<[u32; W]>,
    /// Entry index plus one, or 0.
    table: [u16; N],
    /// The table's places in use: clearing them alone leaves the rest of the cache be.
    used: Vec<u16>,
    last: usize,
}

impl<const W: usize, const N: usize> Palette<W, N> {
    pub(super) const fn new() -> Self {
        Self {
            entries: Vec::new(),
            table: [0; N],
            used: Vec::new(),
            last: 0,
        }
    }

    pub(super) fn entries(&self) -> &[[u32; W]] {
        &self.entries
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        for at in self.used.drain(..) {
            self.table[usize::from(at)] = 0;
        }
        self.last = 0;
    }

    /// `entry`'s index, adding it while there are fewer than `N / 2`.
    #[inline]
    pub(super) fn index(&mut self, entry: [u32; W]) -> Option<usize> {
        // Neighbouring quads mostly repeat one.
        if self.entries.get(self.last) == Some(&entry) {
            return Some(self.last);
        }
        // Each word times its own constant, so that they multiply side by side.
        let hash = entry
            .iter()
            .enumerate()
            .fold(0u32, |hash, (i, &word)| {
                let by = [1, 0x85EB_CA6B_u32, 0xC2B2_AE35][i % 3].rotate_left(5 * (i / 3) as u32);
                hash ^ word.wrapping_mul(by)
            })
            .wrapping_mul(0x9E37_79B9);
        let mut at = (hash >> (32 - N.trailing_zeros())) as usize;
        loop {
            match self.table[at] {
                0 => {
                    if self.entries.len() == N / 2 {
                        return None;
                    }
                    self.entries.push(entry);
                    self.table[at] = self.entries.len() as u16;
                    self.used.push(at as u16);
                    self.last = self.entries.len() - 1;
                    return Some(self.last);
                }
                i if self.entries[i as usize - 1] == entry => {
                    self.last = i as usize - 1;
                    return Some(self.last);
                }
                _ => at = (at + 1) & (N - 1),
            }
        }
    }
}

/// A mesh worker's buffers for `narrow`, kept between meshes.
struct Scratch {
    materials: Palette<3, { 2 * MATERIALS }>,
    grays: Palette<1, { 2 * GRAYS }>,
    /// Each quad's material index over its grey index, or `INDIRECT_PICK`.
    picks: Vec<u32>,
    /// The indirect quads' 24-byte records, in mesh order.
    wide: Vec<[u32; 6]>,
}

const INDIRECT_PICK: u32 = u32::MAX;

thread_local! {
    static SCRATCH: RefCell<Scratch> = const {
        RefCell::new(Scratch {
            materials: Palette::new(),
            grays: Palette::new(),
            picks: Vec::new(),
            wide: Vec::new(),
        })
    };
}

/// Whether a 24-byte record is a cube face a narrow one holds: no alpha codes.
#[inline]
fn is_cube(w: &[u32; 6]) -> bool {
    w[5] & (FULL | RECT) == 0 && w[3] >> 28 == 0 && w[4] >> 24 == 0
}

/// Rewrites `layout`, the 24-byte compact layout of `quads` quads (`packed::layout`), as the
/// narrow one, in place. Leaves it and replies `false` where that would be no smaller.
pub fn narrow(layout: &mut Vec<[u32; 6]>, quads: usize) -> bool {
    if quads == 0 || layout.len() < quads {
        return false;
    }
    SCRATCH.with_borrow_mut(|scratch| narrow_with(layout, quads, scratch))
}

fn narrow_with(layout: &mut Vec<[u32; 6]>, quads: usize, scratch: &mut Scratch) -> bool {
    let Scratch {
        materials,
        grays,
        picks,
        wide: indirect,
    } = scratch;
    materials.clear();
    grays.clear();
    picks.clear();
    indirect.clear();
    for w in &layout[..quads] {
        let pick = is_cube(w)
            .then(|| {
                let m = materials.index([w[0], w[2], w[3] & 0xFFFF])?;
                let g = grays.index([w[1]])?;
                Some((m << 16 | g) as u32)
            })
            .flatten();
        if pick.is_none() {
            indirect.push(*w);
        }
        picks.push(pick.unwrap_or(INDIRECT_PICK));
    }
    // Where the wide layout's vertices and box slots start, after its records' padding.
    let tail = quads.next_multiple_of(4).min(layout.len());
    let records = quads.div_ceil(2);
    let base = (records * 6 + 3 * materials.entries.len())
        .div_ceil(6)
        .next_multiple_of(4);
    let wide = (base + grays.entries.len().div_ceil(6)).next_multiple_of(4);
    let moved = (wide + indirect.len()).next_multiple_of(4);
    let len = moved + (layout.len() - tail);
    if len >= layout.len() || base / 4 >= DISTANCES {
        return false;
    }
    // Indirect records first, their distances counted from where they go.
    let quads_of = picks.iter().enumerate().filter(|p| *p.1 == INDIRECT_PICK);
    for (next, ((i, _), w)) in quads_of.zip(indirect.iter_mut()).enumerate() {
        if w[5] & FULL != 0 {
            // Its distance to its vertices or second slot.
            let boxed = w[5] & BOX != 0;
            let distance = if boxed { w[5] & 0xFFFF } else { w[0] };
            let to = moved + (i + distance as usize - tail) - (wide + next);
            if boxed {
                if to > 0xFFFF {
                    return false;
                }
                w[5] = w[5] & !0xFFFF | to as u32;
            } else {
                w[0] = to as u32;
            }
        }
    }
    // Forwards: record `i` is written at or before where it was read.
    let words: &mut [u32] = bytemuck::cast_slice_mut(layout);
    let mut next = wide;
    for (i, &pick) in picks.iter().enumerate() {
        let slot = i / 2;
        let record = if pick == INDIRECT_PICK {
            next += 1;
            [(next - 1 - slot) as u32, 0, INDIRECT]
        } else {
            let (m, g) = (pick >> 16, pick & 0xFFFF);
            let [w3, w4, w5] = [words[6 * i + 3], words[6 * i + 4], words[6 * i + 5]];
            [
                (w3 >> 16 & 0xFFF) | (w4 & 0xFFF) << 12 | m << 24,
                (w4 >> 12 & 0xFFF) | (w5 & 0xFFF) << 12 | (g & 255) << 24,
                (w5 >> 12 & 0x3_FFFF) | (g >> 8) << 18 | (((base - (slot & !3)) / 4) as u32) << 21,
            ]
        };
        words[3 * i..3 * i + 3].copy_from_slice(&record);
    }
    // Everything written from here ends before `moved`, short of `tail`.
    words[3 * quads..6 * moved].fill(0);
    for (m, entry) in materials.entries.iter().enumerate() {
        let at = 6 * base - 3 * (m + 1);
        words[at..at + 3].copy_from_slice(entry);
    }
    for (g, entry) in grays.entries.iter().enumerate() {
        words[6 * base + g] = entry[0];
    }
    layout[wide..wide + indirect.len()].copy_from_slice(indirect);
    layout.copy_within(tail.., moved);
    layout.truncate(len);
    true
}

/// The 24-byte record of quad `q` of a narrow layout, and the slot its distances count from,
/// as terrain.wgsl's `narrow_record` reads them.
pub fn wide_record(layout: &[[u32; 6]], q: usize) -> ([u32; 6], usize) {
    let words: &[u32] = bytemuck::cast_slice(layout);
    let [w0, w1, w2] = [words[3 * q], words[3 * q + 1], words[3 * q + 2]];
    let slot = q / 2;
    if w2 & INDIRECT != 0 {
        let at = slot + w0 as usize;
        return (layout[at], at);
    }
    let base = 6 * ((slot & !3) + 4 * (w2 >> 21 & 0x3FF) as usize);
    let material = base - 3 * ((w0 >> 24) as usize + 1);
    let gray = base + (w1 >> 24 | (w2 >> 18 & 7) << 8) as usize;
    let record = [
        words[material],
        words[gray],
        words[material + 1],
        words[material + 2] | (w0 & 0xFFF) << 16,
        (w0 >> 12 & 0xFFF) | (w1 & 0xFFF) << 12,
        (w1 >> 12 & 0xFFF) | (w2 & 0x3_FFFF) << 12,
    ];
    (record, slot)
}

#[cfg(test)]
mod tests {
    use super::super::TerrainVertex;
    use super::super::packed::{box_vertex, layout, packed_vertex};
    use super::*;

    /// The top face of a block, lit and shaded unevenly.
    fn face(n: u32) -> [TerrainVertex; 4] {
        let at = [n % 16, n / 16 % 16, n / 256 % 16].map(|c| c as f32);
        let corner = |i: usize, dx: f32, dz: f32| {
            let g = 255 - 10 * ((n % 5) + i as u32);
            TerrainVertex {
                pos: [at[0] + dx, at[1] + 1.0, at[2] + dz],
                uv: [(dx as u16 * 32) << 10, (dz as u16 * 32) << 10],
                layer: (n % 7) as u16,
                light: ((n % 60) as u16) << 2 | (i as u16) << 10,
                color: g | g << 8 | g << 16 | 0xFF00_0000,
            }
        };
        [
            corner(0, 0.0, 0.0),
            corner(1, 0.0, 1.0),
            corner(2, 1.0, 1.0),
            corner(3, 1.0, 0.0),
        ]
    }

    #[test]
    fn narrow_layouts_give_back_every_vertex() {
        let mut solid: Vec<TerrainVertex> = (0..201).flat_map(face).collect();
        // A box quad off the block grid, and a quad no record holds.
        let mut boxed = face(3);
        boxed.iter_mut().for_each(|v| v.pos[0] += 0.01);
        let mut full = face(4);
        full[2].pos[1] += 0.3;
        full[2].pos[0] += 0.2;
        solid[4..8].copy_from_slice(&boxed);
        solid[400..404].copy_from_slice(&full);
        let quads = solid.len() / 4;
        let mut records = layout(&solid, &vec![super::super::packed::WHITE; quads]);
        let wide_len = records.len();
        assert!(narrow(&mut records, quads));
        assert!(records.len() < wide_len * 2 / 3, "{}", records.len());
        for (q, quad) in solid.as_chunks::<4>().0.iter().enumerate() {
            let (words, at) = wide_record(&records, q);
            for (corner, want) in quad.iter().enumerate() {
                let got = if words[5] & FULL == 0 {
                    packed_vertex(&words, corner)
                } else if words[5] & BOX != 0 {
                    box_vertex(&words, &records[at + (words[5] & 0xFFFF) as usize], corner)
                } else {
                    bytemuck::cast(records[at + words[0] as usize + corner])
                };
                assert_eq!(
                    bytemuck::bytes_of(&got),
                    bytemuck::bytes_of(want),
                    "quad {q} corner {corner}"
                );
            }
        }
    }
}
