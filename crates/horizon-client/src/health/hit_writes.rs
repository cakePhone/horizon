//! What a damage hook writes to its hit (`HitHost::entity_push` and the rest).
use super::DamageLevel;
use crate::mobs::{Mob, MobEvent};
use crate::motion::PlayerMotion;
use horizon_core::geometry::Vec3;
use mod_api::{ActiveEffect, EffectKey, EntityRef, LivingRef};
use std::cell::RefCell;

/// One write a damage hook made through `HitHost`.
#[derive(Clone, Debug)]
pub enum HitWrite {
    Push {
        entity: EntityRef,
        delta: [f64; 3],
    },
    SetVelocity {
        entity: EntityRef,
        velocity: [f64; 3],
    },
    SetInvulnerableTime {
        entity: EntityRef,
        ticks: i32,
    },
    AddEffect {
        living: LivingRef,
        effect: ActiveEffect,
    },
    RemoveEffect {
        living: LivingRef,
        effect: EffectKey,
    },
    PlaySound {
        sound: String,
        at: [f64; 3],
        source: mod_api::SoundSource,
        volume: f32,
        pitch: f32,
    },
    SendParticles {
        options: Box<crate::particles::ParticleOptions>,
        state: Option<horizon_world::registry::BlockStateId>,
        at: [f64; 3],
        spread: [f64; 3],
        speed: f64,
        count: i32,
    },
}

/// The writes of a hit: a level's own, or those of the level it was reborrowed from.
/// Allocates nothing until a hook writes.
pub(super) enum HitWriteQueue<'a> {
    Own(RefCell<Vec<HitWrite>>),
    Lent(&'a RefCell<Vec<HitWrite>>),
}
impl Default for HitWriteQueue<'_> {
    fn default() -> Self {
        Self::Own(RefCell::default())
    }
}
impl HitWriteQueue<'_> {
    pub(super) fn queue(&self) -> &RefCell<Vec<HitWrite>> {
        match self {
            Self::Own(queue) => queue,
            Self::Lent(queue) => queue,
        }
    }
}

/// The hurt entity's own fields a hook's write changes before the hit goes on.
struct Own<'a> {
    id: u32,
    velocity: &'a mut Vec3,
    /// Tell the clients its velocity (`Entity.markHurt`).
    sync: &'a mut bool,
    invulnerable_time: &'a mut i32,
}
impl Own<'_> {
    /// Apply `write`, or give it back when it is not one to these fields.
    fn apply(&mut self, write: HitWrite) -> Option<HitWrite> {
        match write {
            HitWrite::Push {
                entity,
                delta: [x, y, z],
            } if entity.id() == self.id => {
                *self.velocity = self.velocity.add_vector(Vec3::new(x, y, z));
                *self.sync = true;
            }
            HitWrite::SetVelocity {
                entity,
                velocity: [x, y, z],
            } if entity.id() == self.id => {
                *self.velocity = Vec3::new(x, y, z);
                *self.sync = true;
            }
            HitWrite::SetInvulnerableTime { entity, ticks } if entity.id() == self.id => {
                *self.invulnerable_time = ticks.max(0);
            }
            other => return Some(other),
        }
        None
    }
}

impl PlayerMotion {
    /// Apply what the hooks of one half of this player's hit wrote. What is not the player's own
    /// velocity or invulnerable time waits for the game (`PlayerHealth::hit_writes`).
    pub(super) fn apply_hit_writes(&mut self, writes: Vec<HitWrite>) {
        for write in writes {
            let mut own = Own {
                id: self.entity_id as u32,
                velocity: &mut self.velocity,
                sync: &mut self.health.sync_velocity,
                invulnerable_time: &mut self.health.invulnerable_time,
            };
            if let Some(write) = own.apply(write) {
                self.health.hit_writes.push(write);
            }
        }
    }
}

impl Mob {
    /// Apply what a hook of this mob's hit wrote on `level`. What is not the mob's own velocity
    /// or invulnerable time waits for the game (`MobEvent::HitWrite`).
    pub(crate) fn apply_hit_writes(&mut self, level: &DamageLevel<'_>) {
        for write in level.take_hit_writes() {
            let mut own = Own {
                id: self.id,
                velocity: &mut self.velocity,
                sync: &mut self.needs_sync,
                invulnerable_time: &mut self.invulnerable_time,
            };
            if let Some(write) = own.apply(write) {
                self.outbox.push(MobEvent::HitWrite(Box::new(write)));
            }
        }
    }
}
