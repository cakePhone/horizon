//! What a damage hook wrote through `HitHost` that the hit could not do itself.
use super::{Game, commands::Target};
use horizon_client::health::HitWrite;
use horizon_core::geometry::Vec3;

impl Game<'_> {
    /// Do what the hooks of the acting player's hits wrote since the last call.
    pub(in crate::game) fn apply_player_hit_writes(&mut self) {
        let Some(player) = &mut self.player else {
            return;
        };
        for write in std::mem::take(&mut player.health.hit_writes) {
            self.apply_hit_write(write);
        }
    }
    /// Do `write` by the writer its handle method uses, so it reaches players, guests and mobs and
    /// their clients are told. One to an entity gone since the hit does nothing.
    pub(in crate::game) fn apply_hit_write(&mut self, write: HitWrite) {
        match write {
            HitWrite::Push { entity, delta } => {
                self.entity_push(entity, delta);
            }
            HitWrite::SetVelocity { entity, velocity } => match self.native_entity_target(entity) {
                // `entity_set_velocity` leaves players out: their client moves them.
                Some(player @ (Target::Player | Target::Guest(_))) => {
                    let [x, y, z] = velocity;
                    self.native_player_motion(player, |_| Vec3::new(x, y, z));
                }
                _ => {
                    self.entity_set_velocity(entity, velocity);
                }
            },
            HitWrite::SetInvulnerableTime { entity, ticks } => {
                self.entity_set_invulnerable_time(entity, ticks);
            }
            HitWrite::AddEffect { living, effect } => {
                self.living_add_effect(living, &effect);
            }
            HitWrite::RemoveEffect { living, effect } => {
                self.living_remove_effect(living, effect);
            }
            HitWrite::PlaySound {
                sound,
                at,
                source,
                volume,
                pitch,
            } => {
                if let Some(level) = self.native_level_here() {
                    self.level_play_sound(level, &sound, at, source, volume, pitch);
                }
            }
            HitWrite::SendParticles {
                options,
                state,
                at,
                spread,
                speed,
                count,
            } => {
                if let Some(level) = self.native_level_here() {
                    self.level_send_particles(level, &options, state, at, spread, speed, count);
                }
            }
        }
    }
}
