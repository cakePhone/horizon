use crate::game::Game;
use horizon_client::command::Context;
use horizon_core::bounding_box::BoundingBox;
use horizon_gameplay::commands::{fillbiome::FillbiomeHost, host::R};

impl FillbiomeHost for Game<'_> {
    fn block_pos_arg(&self, ctx: &Context, name: &str) -> R<[i32; 3]> {
        Game::block_pos_arg(self, ctx, name)
    }
    fn max_block_modifications(&mut self) -> i32 {
        let vanilla_limit = self
            .ui
            .rules
            .int_at(horizon_client::gamerules::vanilla::MAX_BLOCK_MODIFICATIONS);
        let mut limit_override = None;
        self.native_command_block_modification_limit(vanilla_limit, &mut limit_override);
        limit_override.unwrap_or(vanilla_limit).max(1)
    }
    fn biome_index(&self, name: &str) -> Option<usize> {
        world_biomes!(self).list.iter().position(|b| b.name == name)
    }
    fn column_loaded(&self, key: (i32, i32)) -> bool {
        self.world.chunks.contains_key(&key)
    }
    /// `FillBiomeCommand.makeResolver`: preserve the biome outside the box or filter.
    fn fill_biomes_in_column(
        &mut self,
        key: (i32, i32),
        region: BoundingBox,
        filter: Option<&str>,
        target: u16,
    ) -> i32 {
        let Some(chunk) = self.world.chunks.get(&key) else {
            return 0;
        };
        let (base_x, base_z) = (key.0 << 4, key.1 << 4);
        let (lo, hi) = (region.min, region.max);
        let min_x = lo[0].max(base_x);
        let max_x = hi[0].min(base_x + 15);
        let edits = {
            let filter = filter.map(|wanted| self.biome_filter(wanted));
            let mut edits = Vec::new();
            for z in lo[2].max(base_z)..=hi[2].min(base_z + 15) {
                for y in lo[1]..=hi[1] {
                    for x in min_x..=max_x {
                        let current = chunk.biome(x, y, z);
                        if current != target
                            && filter
                                .as_ref()
                                .is_none_or(|matches| matches(world_biomes!(self).name(current)))
                        {
                            edits.push([x, y, z]);
                        }
                    }
                }
            }
            edits
        };
        if edits.is_empty() {
            return 0;
        }
        self.world.chunks.mutate_chunk(key, |chunk| {
            let chunk = std::sync::Arc::make_mut(chunk);
            for &[x, y, z] in &edits {
                chunk.set_biome_block(x, y, z, target);
            }
        });
        edits.len() as i32
    }
    fn commit_biome_columns(
        &mut self,
        touched: &std::collections::HashSet<(i32, i32)>,
        columns: &[(i32, i32)],
    ) {
        Game::commit_biome_columns(self, touched, columns);
    }
}
