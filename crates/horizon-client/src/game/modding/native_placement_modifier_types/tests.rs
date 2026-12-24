use super::super::native_feature_types::tests::{Fixed, registry};
use super::*;
use crate::game::api_values::install_parts;
use horizon_world::registry::{BlockRegistry, BlockStateId};
use mod_api::{
    DatapackField, DatapackFieldKind, DatapackValue, FeatureError, Hooks, ModEntry, Registrar,
    RegistrationContext,
};

/// `{"type": "test:band", "above": n, "copies": c}`: keeps a position over a surface n or higher
/// and over a solid block, moved to the surface, c times, each one draw further along x.
struct Band;
fn band_config() -> Vec<DatapackField> {
    vec![
        DatapackField::required("above", DatapackFieldKind::Int { min: 0, max: 319 }),
        DatapackField::with_default(
            "copies",
            DatapackFieldKind::Int { min: 1, max: 4 },
            DatapackValue::Int(1),
        ),
    ]
}
impl PlacementModifierType for Band {
    fn positions(
        &self,
        context: &mut dyn PlacementModifierContext,
        [x, _, z]: [i32; 3],
    ) -> Result<Vec<[i32; 3]>, FeatureError> {
        let int = |context: &dyn PlacementModifierContext, name| match context.config().get(name) {
            Some(DatapackValue::Int(value)) => *value as i32,
            _ => panic!("the schema has {name}"),
        };
        let (above, copies) = (int(context, "above"), int(context, "copies"));
        let Some(y) = context.height(HeightmapType::WorldSurfaceWg, x, z) else {
            return Ok(Vec::new());
        };
        let ground = context.block([x, y - 1, z]);
        if y < above || ground.is_none_or(|state| context.is_air(state)) {
            return Ok(Vec::new());
        }
        Ok((0..copies)
            .map(|copy| [x + copy * context.random().next_int_bound(8), y, z])
            .collect())
    }
}

/// Stone below a surface at 64 where x is even, air elsewhere.
struct World(&'static BlockRegistry);
impl ModPlacementWorld for World {
    fn registry(&self) -> Option<&BlockRegistry> {
        Some(self.0)
    }
    fn block(&mut self, [x, y, _]: [i32; 3]) -> Option<BlockStateId> {
        self.0.default_state(if y < 64 && x % 2 == 0 {
            "minecraft:stone"
        } else {
            "minecraft:air"
        })
    }
    fn block_in_tag(&mut self, _: [i32; 3], _: &str) -> Option<bool> {
        None
    }
    fn biome(&mut self, _: [i32; 3]) -> Option<&str> {
        None
    }
    fn height(
        &mut self,
        _: horizon_world::heightmap::HeightmapType,
        _: i32,
        _: i32,
    ) -> Option<i32> {
        Some(64)
    }
    fn seed(&mut self) -> Option<i64> {
        None
    }
    fn dimension(&mut self) -> Option<&str> {
        None
    }
    fn min_y(&mut self) -> Option<i32> {
        Some(-64)
    }
    fn max_y(&mut self) -> Option<i32> {
        Some(319)
    }
}

/// The engine finds the mod's type under its namespaced id, reads the config against its schema,
/// and the mod's rule answers from the engine's world and random.
#[test]
fn a_registered_modifier_type_decodes_and_gives_positions() {
    struct Registers;
    #[mod_api::__subscriptions]
    impl Hooks for Registers {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            r.register_placement_modifier_type("band", band_config(), Band);
        }
    }
    install_parts(&[ModEntry::new("test", Box::new(Registers))]).unwrap();
    let registry = registry();
    let types = installed_types();
    let decode = |json: &str| types["test:band"].decode(json);
    let mut world = World(registry);

    let one = decode(r#"{"type":"test:band","above":60}"#).unwrap();
    assert_eq!(
        one.positions(&mut world, &mut Fixed(3), [4, 0, 9]),
        Ok(vec![[4, 64, 9]]),
        "`copies` takes its default"
    );
    assert_eq!(
        one.positions(&mut world, &mut Fixed(3), [5, 0, 9]),
        Ok(Vec::new()),
        "air below the surface"
    );
    let three = decode(r#"{"type":"test:band","above":60,"copies":3}"#).unwrap();
    assert_eq!(
        three.positions(&mut world, &mut Fixed(3), [4, 0, 9]),
        Ok(vec![[4, 64, 9], [7, 64, 9], [10, 64, 9]])
    );
    let high = decode(r#"{"type":"test:band","above":65}"#).unwrap();
    assert_eq!(
        high.positions(&mut world, &mut Fixed(3), [4, 0, 9]),
        Ok(Vec::new())
    );

    let refused = |json: &str| decode(json).err().unwrap_or_default();
    let missing = refused(r#"{"type":"test:band"}"#);
    assert!(
        missing.contains("MissingField") && missing.contains("above"),
        "{missing}"
    );
    let unknown = refused(r#"{"type":"test:band","above":1,"below":2}"#);
    assert!(
        unknown.contains("UnknownField") && unknown.contains("below"),
        "{unknown}"
    );
}

/// Each type a mod may not register is refused at startup, naming the mod; a feature type may
/// share a modifier type's id, as vanilla keeps them in two registries.
#[test]
fn invalid_modifier_types_refuse_registration() {
    struct Invalid;
    #[mod_api::__subscriptions]
    impl Hooks for Invalid {
        fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
            r.register_placement_modifier_type("band", band_config(), Band);
            r.register_placement_modifier_type("band", band_config(), Band);
            r.register_placement_modifier_type("other:band", band_config(), Band);
            let mut typed = band_config();
            typed.push(DatapackField::with_default(
                "type",
                DatapackFieldKind::Bool,
                DatapackValue::Bool(false),
            ));
            r.register_placement_modifier_type("typed", typed, Band);
        }
    }
    let errors = install_parts(&[ModEntry::new("test", Box::new(Invalid))]).unwrap_err();
    let expected = [
        "test registered placement modifier type test:band twice",
        "test declares \"other:band\" in unowned namespace \"other\"",
        "test registered placement modifier type test:typed with a config field named \"type\", \
         which placed feature JSON uses for the type's own id",
    ];
    assert_eq!(errors.len(), expected.len(), "{errors:?}");
    for (error, expected) in errors.iter().zip(expected) {
        assert!(error.contains(expected), "{error}");
    }
}

/// A wasm mod's registration of a modifier type stops loading, naming the type.
#[test]
#[should_panic(expected = "placement modifier type \"band\": a wasm mod cannot register")]
fn a_wasm_mods_modifier_type_is_refused_by_name() {
    struct Guest;
    impl mod_api::FeaturesRegistrar for Guest {}
    mod_api::FeaturesRegistrar::add_placement_modifier_type(
        &mut Guest,
        "band",
        Vec::new(),
        Arc::new(Band),
    );
}
