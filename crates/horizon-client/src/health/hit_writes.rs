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

impl DamageLevel<'_> {
    /// Apply the queued writes to the hurt entity `id`'s own velocity and invulnerable time,
    /// before its hit goes on. The rest stay queued, as one to an invulnerable time not given
    /// here does. True when the velocity was written: its clients are told
    /// (`Entity.markHurt`).
    pub fn apply_own_hit_writes(
        &self,
        id: u32,
        velocity: &mut Vec3,
        mut invulnerable_time: Option<&mut i32>,
    ) -> bool {
        let mut moved = false;
        self.hit_writes
            .queue()
            .borrow_mut()
            .retain(|write| match *write {
                HitWrite::Push {
                    entity,
                    delta: [x, y, z],
                } if entity.id() == id => {
                    *velocity = velocity.add_vector(Vec3::new(x, y, z));
                    moved = true;
                    false
                }
                HitWrite::SetVelocity {
                    entity,
                    velocity: [x, y, z],
                } if entity.id() == id => {
                    *velocity = Vec3::new(x, y, z);
                    moved = true;
                    false
                }
                HitWrite::SetInvulnerableTime { entity, ticks } if entity.id() == id => {
                    match &mut invulnerable_time {
                        Some(time) => {
                            **time = ticks.max(0);
                            false
                        }
                        None => true,
                    }
                }
                _ => true,
            });
        moved
    }
}

impl PlayerMotion {
    /// Apply what the hooks of this player's hit wrote on `level`. What is not the player's own
    /// velocity or invulnerable time waits for the game (`PlayerHealth::hit_writes`).
    pub(crate) fn apply_hit_writes(&mut self, level: &DamageLevel<'_>) {
        if level.apply_own_hit_writes(
            self.entity_id as u32,
            &mut self.velocity,
            Some(&mut self.health.invulnerable_time),
        ) {
            self.health.sync_velocity = true;
            self.health.velocity_written = true;
        }
        self.health.hit_writes.append(&mut level.take_hit_writes());
    }
}

impl Mob {
    /// Apply what a hook of this mob's hit wrote on `level`. What is not the mob's own velocity
    /// or invulnerable time waits for the game (`MobEvent::HitWrite`).
    pub(crate) fn apply_hit_writes(&mut self, level: &DamageLevel<'_>) {
        self.needs_sync |= level.apply_own_hit_writes(
            self.id,
            &mut self.velocity,
            Some(&mut self.invulnerable_time),
        );
        for write in level.take_hit_writes() {
            self.outbox.push(MobEvent::HitWrite(Box::new(write)));
        }
    }
}
