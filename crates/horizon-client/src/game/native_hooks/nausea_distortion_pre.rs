use super::*;

impl Game<'_> {
    /// Before Nausea spins the view or draws its swirl: the mods may fade that part through
    /// `strength` or set `canceled` to leave it out. Client-side.
    pub(in crate::game) fn native_nausea_distortion_pre(
        &self,
        call: mod_api::__private::NauseaDistortionPreCall<'_>,
    ) {
        self.fire_nausea_distortion_pre(call);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::native_entity_refs::tests::with_client_game;
    use horizon_client::{
        effects::EffectInstance,
        hud_overlays::{CameraOverlays, confusion_strength},
        motion::PlayerMotion,
        options_file::V,
    };
    use horizon_core::geometry::Vec3;
    use mod_api::{ClientHost, Flow, Hooks, ModEntry, NauseaDistortion, NauseaDistortionPreEvent};
    use mod_platform::testing::with_mods;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Copy)]
    enum Answer {
        Keep,
        Set(f32),
        Cancel,
    }

    #[derive(Default)]
    struct Heard {
        answer: Option<Answer>,
        asked: Vec<(NauseaDistortion, f32)>,
    }

    struct Nausea(Arc<Mutex<Heard>>);

    #[mod_api::__subscriptions]
    impl Hooks for Nausea {
        fn nausea_distortion_pre(
            &self,
            _: &dyn ClientHost,
            event: &mut NauseaDistortionPreEvent,
        ) -> Flow {
            let mut heard = self.0.lock().unwrap();
            heard.asked.push((event.part, event.strength));
            match heard.answer.unwrap_or(Answer::Keep) {
                Answer::Keep => Flow::Continue,
                Answer::Set(strength) => {
                    event.strength = strength;
                    Flow::Continue
                }
                Answer::Cancel => Flow::Cancel,
            }
        }
    }

    /// A mod hears Nausea's spin and swirl and may fade or cancel each, the portal's spin staying.
    #[test]
    #[ignore = "daily"]
    fn a_mod_fades_and_cancels_nausea_distortion() {
        let heard: Arc<Mutex<Heard>> = Arc::default();
        let mods: mod_api::Mods =
            vec![ModEntry::new("nausea", Box::new(Nausea(heard.clone())))].into();
        with_mods(mods, || {
            with_client_game(|game| {
                let mut player = PlayerMotion::new(game.motion, Vec3::ZERO).unwrap();
                player.position = Vec3::new(0.5, 64.0, 0.5);
                game.player = Some(player);
                game.potions
                    .effects
                    .add(EffectInstance::new("nausea", 600, 0));
                game.screen_fx.nausea = 1.0;
                game.screen_fx.o_nausea = 1.0;
                game.screen_fx.spinning_time = 40.0;
                let distortion = |game: &mut Game<'_>, scale| {
                    game.settings
                        .file
                        .set("screenEffectScale", V::Double(scale));
                };
                let answer = |answer| {
                    let mut heard = heard.lock().unwrap();
                    heard.answer = Some(answer);
                    heard.asked.clear();
                };
                let asked = || heard.lock().unwrap().asked.clone();
                let spin = |game: &Game<'_>| game.spinning_matrix(0.0);
                // The strength of the swirl left to draw at Distortion Effects 0%.
                let swirl = |game: &Game<'_>| {
                    let mut overlays = CameraOverlays {
                        nausea: 1.0,
                        ..CameraOverlays::default()
                    };
                    game.ask_nausea_overlay(&mut overlays);
                    confusion_strength(&overlays)
                };
                // The frame asks too.
                let frame = |game: &Game<'_>| {
                    game.screen_quads(0.0, [1000, 500], 1.0, [0.0; 16]);
                };

                distortion(game, 1.0);
                answer(Answer::Keep);
                let vanilla = spin(game);
                assert_ne!(vanilla, glam::Mat4::IDENTITY);
                answer(Answer::Keep);
                spin(game);
                frame(game);
                assert_eq!(asked(), [(NauseaDistortion::Spin, 1.0)]);
                answer(Answer::Set(f32::NAN));
                assert_eq!(spin(game), vanilla);
                answer(Answer::Set(0.5));
                let faded = spin(game);
                assert!(faded != vanilla && faded != glam::Mat4::IDENTITY);
                answer(Answer::Cancel);
                assert_eq!(spin(game), glam::Mat4::IDENTITY);

                game.screen_fx.portal = 0.5;
                game.screen_fx.o_portal = 0.5;
                assert_eq!(
                    spin(game),
                    horizon_client::camera::spinning_effect_matrix(0.5, 40.0),
                    "the portal still spins"
                );
                game.screen_fx.portal = 0.0;
                game.screen_fx.o_portal = 0.0;

                // In between, Spin comes in before Distortion Effects and Overlay after it.
                distortion(game, 0.5);
                answer(Answer::Keep);
                spin(game);
                frame(game);
                assert_eq!(
                    asked(),
                    [
                        (NauseaDistortion::Spin, 1.0),
                        (NauseaDistortion::Overlay, 0.5)
                    ]
                );
                // A portal's overlay replaces the swirl, which is then not asked about.
                game.screen_fx.portal = 0.5;
                game.screen_fx.o_portal = 0.5;
                answer(Answer::Keep);
                spin(game);
                frame(game);
                assert_eq!(asked(), [(NauseaDistortion::Spin, 1.0)]);
                game.screen_fx.portal = 0.0;
                game.screen_fx.o_portal = 0.0;

                distortion(game, 0.0);
                answer(Answer::Keep);
                assert_eq!(spin(game), glam::Mat4::IDENTITY);
                frame(game);
                assert_eq!(asked(), [(NauseaDistortion::Overlay, 1.0)]);
                assert_eq!(swirl(game), Some(1.0));
                answer(Answer::Set(f32::NAN));
                assert_eq!(swirl(game), Some(1.0));
                answer(Answer::Set(0.5));
                assert_eq!(swirl(game), Some(0.5));
                answer(Answer::Set(0.0));
                assert_eq!(swirl(game), None);
                answer(Answer::Cancel);
                assert_eq!(swirl(game), None);
            });
        });
    }
}
