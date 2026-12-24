//! `/fillbiome`.
use super::host::{CommandHost, R};
use horizon_client::{
    command::{Arg, Context},
    text::Text,
};
use horizon_core::bounding_box::BoundingBox;

/// What `/fillbiome` needs from the game: the world's biomes and its position arguments.
pub trait FillbiomeHost: CommandHost {
    /// `BlockPosArgument.getLoadedBlockPos`.
    fn block_pos_arg(&self, ctx: &Context, name: &str) -> R<[i32; 3]>;
    /// The `max_block_modifications` game rule.
    fn max_block_modifications(&mut self) -> i32;
    /// The index of the biome named `name` in the world's biome table.
    fn biome_index(&self, name: &str) -> Option<usize>;
    /// Whether the column `key` is loaded.
    fn column_loaded(&self, key: (i32, i32)) -> bool;
    /// Replaces the matching blocks of a loaded column within the box and counts the changes.
    fn fill_biomes_in_column(
        &mut self,
        key: (i32, i32),
        region: BoundingBox,
        filter: Option<&str>,
        target: u16,
    ) -> i32;
    /// The tail of a biome change: save, re-mesh and resend the `touched` columns.
    fn commit_biome_columns(
        &mut self,
        touched: &std::collections::HashSet<(i32, i32)>,
        columns: &[(i32, i32)],
    );
}

fn num(n: impl std::fmt::Display) -> Text {
    Text::literal(n.to_string())
}

/// `FillBiomeCommand.fill`: replace biomes in the inclusive block box.
pub fn fillbiome(host: &mut dyn FillbiomeHost, ctx: &Context) -> R<i32> {
    let Some(Arg::Resource(biome)) = ctx.get("biome").cloned() else {
        return Ok(0);
    };
    // BlockPosArgument.getLoadedBlockPos on both corners first.
    let (a, b) = (
        host.block_pos_arg(ctx, "from")?,
        host.block_pos_arg(ctx, "to")?,
    );
    // FillBiomeCommand.fill measures the original block box, including both endpoints.
    let region = BoundingBox::from_corners(a, b);
    let (lo, hi) = (region.min, region.max);
    let span = |i: usize| i64::from(hi[i]) - i64::from(lo[i]) + 1;
    let volume = span(0).saturating_mul(span(1)).saturating_mul(span(2));
    let limit = host.max_block_modifications();
    if volume > i64::from(limit) {
        return Err(host.error("commands.fillbiome.toobig", &[&limit, &volume]));
    }
    let Some(target) = host.biome_index(&biome) else {
        return Err(host.error(
            "argument.resource.not_found",
            &[&biome, &"minecraft:worldgen/biome"],
        ));
    };
    let filter = match ctx.get("filter") {
        Some(Arg::Resource(f)) => Some(f.as_str()),
        _ => None,
    };
    let mut columns = Vec::new();
    for cz in (lo[2] >> 4)..=(hi[2] >> 4) {
        for cx in (lo[0] >> 4)..=(hi[0] >> 4) {
            if !host.column_loaded((cx, cz)) {
                return Err(host.error("argument.pos.unloaded", &[]));
            }
            columns.push((cx, cz));
        }
    }
    let mut changed = 0;
    let mut touched = std::collections::HashSet::new();
    columns.retain(|&key| {
        let count = host.fill_biomes_in_column(key, region, filter, target as u16);
        changed += count;
        if count > 0 {
            touched.insert(key);
        }
        count > 0
    });
    if changed == 0 {
        return Err(host.error("commands.fillbiome.no_changes", &[]));
    }
    host.commit_biome_columns(&touched, &columns);
    host.feedback(Text::translate(
        "commands.fillbiome.success.count",
        &[
            num(changed),
            num(lo[0]),
            num(lo[1]),
            num(lo[2]),
            num(hi[0]),
            num(hi[1]),
            num(hi[2]),
        ],
    ));
    Ok(changed)
}
