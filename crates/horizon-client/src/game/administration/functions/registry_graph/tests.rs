use super::*;
use serde_json::json;

fn predicate(graph: &mut Graph, id: &str, value: Value) {
    graph
        .values
        .insert(Key::element(Registry::Predicate, id.into()), value);
}

fn truth() -> Value {
    json!({"type": "minecraft:all_of", "terms": []})
}

#[test]
fn shared_targets_and_unknown_fields_are_not_cycles_or_references() {
    let mut graph = Graph::default();
    predicate(&mut graph, "minecraft:target", truth());
    predicate(
        &mut graph,
        "p:left",
        json!({"type":"any_of", "terms":"target"}),
    );
    predicate(
        &mut graph,
        "p:right",
        json!({"type":"inverted", "term":"target"}),
    );
    predicate(
        &mut graph,
        "p:diamond",
        json!({"type":"all_of", "terms":["p:left", "p:right"],
        "unused": {"condition":"p:missing"}}),
    );
    assert!(graph.validate().is_ok());
}

#[test]
fn binding_errors_precede_cycles_and_include_inline_holders() {
    let mut graph = Graph::default();
    predicate(
        &mut graph,
        "p:bad",
        json!({"type":"all_of", "terms":[
        {"type":"inverted", "term":"p:missing"}, "p:absent"]}),
    );
    predicate(
        &mut graph,
        "p:loop",
        json!({"type":"inverted", "term":"p:loop"}),
    );
    let error = graph.validate().err().unwrap();
    assert!(error.binding);
    assert_eq!(
        error.lines,
        [
            "Unbound values in registry ResourceKey[minecraft:root / minecraft:predicate]: [p:absent, p:missing]"
        ]
    );
}

#[test]
fn cycles_keep_the_vanilla_field_paths_from_each_root() {
    let mut graph = Graph::default();
    predicate(
        &mut graph,
        "prg:ref",
        json!({"type":"all_of", "terms":"prg:loop"}),
    );
    predicate(
        &mut graph,
        "prg:loop",
        json!({"type":"inverted", "term":"prg:ref"}),
    );
    let error = graph.validate().err().unwrap();
    assert!(!error.binding);
    assert_eq!(
        error.lines,
        [
            "Found loot table element validation problem in {prg:loop@minecraft:predicate}.term->{prg:ref@minecraft:predicate}.terms[0]: prg:loop of type minecraft:predicate is recursively called",
            "Found loot table element validation problem in {prg:ref@minecraft:predicate}.terms[0]->{prg:loop@minecraft:predicate}.term: prg:ref of type minecraft:predicate is recursively called",
        ]
    );
}

#[test]
fn tags_expand_nested_optional_entries_and_detect_predicate_recursion() {
    let mut graph = Graph::default();
    predicate(&mut graph, "p:target", truth());
    predicate(
        &mut graph,
        "p:ref",
        json!({"type":"any_of", "terms":"#p:yes"}),
    );
    let yes = Key {
        registry: Registry::Predicate,
        id: "p:yes".into(),
        tag: true,
    };
    let nested = Key {
        id: "p:nested".into(),
        ..yes.clone()
    };
    graph.tags.insert(
        yes.clone(),
        vec![("#p:nested".into(), true), ("p:absent".into(), false)],
    );
    graph
        .tags
        .insert(nested.clone(), vec![("p:target".into(), true)]);
    let tags = graph.validate().ok().unwrap();
    let mut predicates = BTreeMap::from([(
        "p:ref".into(),
        graph.values[&Key::element(Registry::Predicate, "p:ref".into())].clone(),
    )]);
    tags.expand_predicates(&mut predicates);
    assert_eq!(predicates["p:ref"]["terms"], json!(["p:target"]));
    graph.tags.insert(nested, vec![("p:ref".into(), true)]);
    let error = graph.validate().err().unwrap();
    assert!(!error.binding);
    assert!(
        error
            .lines
            .iter()
            .any(|line| line.ends_with("p:ref of type minecraft:predicate is recursively called"))
    );
}

#[test]
fn required_tag_entries_bind_even_when_no_predicate_uses_the_tag() {
    let mut graph = Graph::default();
    let tag = Key {
        registry: Registry::Predicate,
        id: "p:tag".into(),
        tag: true,
    };
    graph.tags.insert(tag, vec![("p:missing".into(), true)]);
    let error = graph.validate().err().unwrap();
    assert_eq!(
        error.lines,
        [
            "Unbound values in registry ResourceKey[minecraft:root / minecraft:predicate]: [p:missing]"
        ]
    );
}

#[test]
fn an_undefined_tag_is_not_an_empty_valid_holder_set() {
    let mut graph = Graph::default();
    predicate(
        &mut graph,
        "p:ref",
        json!({"type":"all_of", "terms":"#p:none"}),
    );
    assert_eq!(
        graph.validate().err().unwrap().lines,
        ["Unbound tags in registry ResourceKey[minecraft:root / minecraft:predicate]: [p:none]"]
    );
}

#[test]
fn missing_predicates_in_other_registries_and_number_providers_refuse_the_candidate() {
    let cases = [
        (
            Registry::Table,
            json!({"pools":[{"rolls":1, "entries":[{
                "type":"loot_table", "value":{"pools":[{"condition":"p:missing", "rolls":1, "entries":[]}]}
            }]}]}),
        ),
        (
            Registry::Modifier,
            json!({"type":"filtered", "item_filter":{}, "on_pass":{
                "type":"set_count", "count":1, "condition":"p:missing"
            }}),
        ),
        (
            Registry::Predicate,
            json!({"type":"int_value_check", "value":1, "test":{
                "type":"conditional", "condition":"p:missing", "on_true":1
            }}),
        ),
        (
            Registry::Float,
            json!({"type":"number_dispatcher", "cases":[{
                "condition":"p:missing", "value":1
            }]}),
        ),
        (
            Registry::Advancement,
            json!({"criteria":{"child":{
                "trigger":"bred_animals", "conditions":{"parent":"p:missing"}
            }}}),
        ),
    ];
    for (registry, value) in cases {
        let mut graph = Graph::default();
        graph
            .values
            .insert(Key::element(registry, "p:root".into()), value);
        assert_eq!(
            graph.validate().err().unwrap().lines,
            [
                "Unbound values in registry ResourceKey[minecraft:root / minecraft:predicate]: [p:missing]"
            ],
            "{}",
            registry.directory()
        );
    }
}

#[test]
fn a_number_and_predicate_can_form_a_cross_registry_cycle() {
    let mut graph = Graph::default();
    predicate(
        &mut graph,
        "p:chance",
        json!({"type":"float_value_check", "value":"p:number", "test":1}),
    );
    graph.values.insert(
        Key::element(Registry::Float, "p:number".into()),
        json!({
            "type":"conditional", "condition":"p:chance", "on_true":1
        }),
    );
    let error = graph.validate().err().unwrap();
    assert!(!error.binding);
    assert!(
        error
            .lines
            .iter()
            .any(|line| line.contains("minecraft:context_float_provider"))
    );
}

#[test]
fn table_entries_bind_appended_items_and_runtime_loot_kinds_only() {
    struct CustomLoot;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for CustomLoot {
        fn loot_function(&self, event: &mut mod_api::LootFunctionEvent<'_>) {
            event.stack.count = 2;
        }
        fn loot_condition(&self, event: &mut mod_api::LootConditionEvent<'_>) {
            event.holds = true;
        }
    }
    let mut registries = Registries::default();
    for (name, ids) in [
        (
            "minecraft:item",
            vec!["minecraft:stone", "minecraft:torch", "aaa:widget"],
        ),
        ("minecraft:loot_condition_type", vec!["minecraft:inverted"]),
        ("minecraft:loot_function_type", vec!["minecraft:set_count"]),
    ] {
        registries.by_registry.entry(name.into()).or_default().ids =
            ids.into_iter().map(String::from).collect();
    }
    let mut graph = Graph {
        fields: fields::Fields::new(registries),
        ..Graph::default()
    };
    let table = Key::element(Registry::Table, "p:table".into());
    graph.values.insert(
        table.clone(),
        json!({"pools":[{"rolls":1,"entries":[{
            "type":"item","name":"aaa:widget","condition":{"type":"aaa:enabled"},
            "modifier":{"type":"aaa:double"}
        }]}]}),
    );
    mod_platform::testing::with_mods(
        vec![mod_api::ModEntry::new("aaa", Box::new(CustomLoot))].into(),
        || {
            assert!(graph.validate().is_ok());
            let entry = &mut graph.values.get_mut(&table).unwrap()["pools"][0]["entries"][0];
            entry["name"] = json!("aaa:absent");
            entry["condition"]["type"] = json!("minecraft:no_condition");
            entry["modifier"]["type"] = json!("minecraft:no_function");
            let errors = graph.validate().err().unwrap().lines.join("\n");
            for missing in [
                "aaa:absent",
                "minecraft:no_condition",
                "minecraft:no_function",
            ] {
                assert!(errors.contains(missing), "{errors}");
            }
        },
    );
}

#[test]
fn a_future_container_loot_table_is_bound_without_being_called() {
    let mut graph = Graph::default();
    let table = Key::element(Registry::Table, "p:table".into());
    graph.values.insert(
        table.clone(),
        json!({"modifier":{
            "type":"set_loot_table", "loot_table_id":"p:table"
        }}),
    );
    assert!(graph.validate().is_ok());
    graph.values.get_mut(&table).unwrap()["modifier"]["loot_table_id"] = json!("p:missing");
    assert!(graph.validate().err().unwrap().binding);
}

#[test]
fn invalid_reference_identifiers_are_not_silently_ignored() {
    let mut graph = Graph::default();
    predicate(
        &mut graph,
        "p:ref",
        json!({"type":"inverted", "term":"Not An Id"}),
    );
    let error = graph.validate().err().unwrap();
    assert!(error.binding);
    assert!(error.lines[0].contains("Not An Id"));
}

#[test]
fn codec_only_references_bind_without_following_unchecked_cycles() {
    let mut graph = Graph::default();
    predicate(
        &mut graph,
        "p:chance",
        json!({"type":"random_chance", "chance":{
            "type":"conditional", "condition":"p:chance", "on_true":1
        }}),
    );
    assert!(graph.validate().is_ok());
    predicate(
        &mut graph,
        "p:chance",
        json!({"type":"random_chance", "chance":{
            "type":"conditional", "condition":"p:missing", "on_true":1
        }}),
    );
    assert!(graph.validate().err().unwrap().binding);
}

#[test]
fn only_the_highest_resource_and_replaced_tag_entries_are_admitted() {
    let dir = horizon_client::datapack::temp_folder().unwrap();
    let write = |pack: &str, path: &str, bytes: &[u8]| {
        let path = dir.join(pack).join("data/p").join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    write("low", "predicate/target.json", b"not JSON");
    write(
        "low",
        "tags/predicate/yes.json",
        br#"{"values":["p:missing"]}"#,
    );
    write(
        "high",
        "predicate/target.json",
        br#"{"type":"all_of","terms":[]}"#,
    );
    write(
        "high",
        "predicate/ref.json",
        br##"{"type":"any_of","terms":"#p:yes"}"##,
    );
    write(
        "high",
        "tags/predicate/yes.json",
        br#"{"replace":true,"values":["p:target"]}"#,
    );
    let low = DataPack::builtin(&dir.join("low"));
    let high = DataPack::builtin(&dir.join("high"));
    let mod_data = ModData {
        source: &ResourceSource::default(),
        root: &dir,
    };
    let conditions = LoadConditions::default();
    let check = |packs: &[&DataPack]| {
        let none = BTreeMap::new();
        check(packs, Registries::default(), &conditions, &mod_data, &none)
    };
    assert!(check(&[&low, &high]).is_ok());
    assert!(check(&[&high, &low]).is_err());
    write(
        "high",
        "tags/predicate/yes.json",
        br#"{"replace":false,"values":["p:target"]}"#,
    );
    assert!(
        check(&[&low, &high])
            .err()
            .unwrap()
            .lines
            .iter()
            .any(|line| line.contains("p:missing"))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// A content mod's bad files are left out, with what only they made valid, and the rest of the mod
/// stays. The same files in a world's pack refuse the load.
#[test]
fn a_mods_bad_files_are_skipped_and_a_world_packs_refuse_the_load() {
    use horizon_assets::resource_source::Resource;
    let vanilla = tempfile::tempdir().unwrap();
    let truth = r#"{"type":"minecraft:all_of","terms":[]}"#;
    let replaced = vanilla.path().join("data/minecraft/predicate/replaced.json");
    std::fs::create_dir_all(replaced.parent().unwrap()).unwrap();
    std::fs::write(&replaced, truth).unwrap();
    let files = [
        ("p/predicate/good", truth),
        ("p/predicate/no_type", r#"{"terms":[]}"#),
        ("p/predicate/unbound", r#"{"type":"inverted","term":"p:no_type"}"#),
        ("p/predicate/loop", r#"{"type":"inverted","term":"p:loop"}"#),
        ("p/tags/predicate/yes", r#"{"values":["p:good","p:missing"]}"#),
        ("p/loot_table/no_rolls", r#"{"pools":[{"entries":[]}]}"#),
        ("minecraft/predicate/replaced", "[]"),
    ];
    let source = ResourceSource::indexed(
        files
            .map(|(name, text)| {
                let file = Resource::bytes(text.into()).owned_by("doors".into());
                (format!("data/{name}.json"), file)
            })
            .into(),
    );
    let mod_data = ModData {
        source: &source,
        root: vanilla.path(),
    };
    let check = |id: &str| {
        let pack = DataPack::from_source(id.into(), source.clone());
        check(
            &[&pack],
            Registries::default(),
            &LoadConditions::default(),
            &mod_data,
            &BTreeMap::new(),
        )
    };
    let (_, skipped) = check("vanilla").unwrap();
    let mut predicates = BTreeMap::from(
        ["p:good", "p:no_type", "p:loop", "p:unbound", "minecraft:replaced"]
            .map(|id| (id.to_owned(), Value::Null)),
    );
    skipped.restore("predicate", &mut predicates);
    let truth = serde_json::from_str(truth).unwrap();
    assert_eq!(
        predicates,
        BTreeMap::from([
            ("p:good".to_owned(), Value::Null),
            ("minecraft:replaced".to_owned(), truth),
        ])
    );
    assert!(skipped.contains("loot_table/p:no_rolls"));
    assert!(check("world").is_err());
}

/// Vanilla's file of a tag and the mods' reach the check as one. Only the entries that name nothing
/// go: those vanilla has too stay, and so do the other mods'. A world pack's own still refuse.
#[test]
fn a_mods_tag_entries_that_name_nothing_leave_the_others() {
    use horizon_assets::resource_source::Resource;
    let truth = r#"{"type":"minecraft:all_of","terms":[]}"#;
    // `minecraft:x` is vanilla's and the first mod's, `one` and `two` are a mod's each.
    let merged = r##"{"values":["minecraft:x","minecraft:x","one:good","one:missing","#one:none",
        "two:good","two:missing","#two:loop","#two:partly"],"horizon:vanilla_entries":1}"##;
    let pack = |id: &str, files: &[(&str, &str)]| {
        let files = files.iter().map(|(name, text)| {
            let file = Resource::bytes((*text).into()).owned_by("one, two".into());
            (format!("data/{name}.json"), file)
        });
        let source = ResourceSource::indexed(files.collect());
        (DataPack::from_source(id.into(), source.clone()), source)
    };
    let (content, source) = pack(
        "vanilla",
        &[
            ("minecraft/predicate/x", truth),
            ("one/predicate/good", truth),
            ("two/predicate/good", truth),
            ("two/predicate/broken", "{}"),
            ("minecraft/tags/predicate/t", merged),
            ("two/tags/predicate/loop", r##"{"values":["#two:loop"]}"##),
            (
                "two/tags/predicate/partly",
                r##"{"values":["two:broken","#two:none","two:good"]}"##,
            ),
            (
                "one/predicate/user",
                r##"{"type":"minecraft:any_of","terms":"#minecraft:t"}"##,
            ),
        ],
    );
    let mod_data = ModData {
        source: &source,
        root: std::path::Path::new(""),
    };
    let conditions = LoadConditions::default();
    let check = |packs: &[&DataPack]| {
        let none = BTreeMap::new();
        check(packs, Registries::default(), &conditions, &mod_data, &none)
    };
    let user = || json!({"type":"minecraft:any_of","terms":"#minecraft:t"});
    let (tags, skipped) = check(&[&content]).unwrap();
    let mut predicates = BTreeMap::from([("one:user".to_owned(), user())]);
    tags.expand_predicates(&mut predicates);
    assert_eq!(
        predicates["one:user"]["terms"],
        json!(["minecraft:x", "one:good", "two:good"])
    );
    assert!(skipped.contains("predicate/two:broken"));
    assert!(!skipped.contains("predicate/one:user"));
    let (world, _) = pack(
        "world",
        &[("minecraft/tags/predicate/t", r#"{"values":["one:missing"]}"#)],
    );
    let error = check(&[&content, &world]).err().unwrap();
    assert!(error.to_string().contains("one:missing"), "{error}");

    // A pack hides the predicate vanilla's own entry names: refused, though the mods name it too.
    let filter = r#"{"pack":{},"filter":{"block":[{"namespace":"minecraft","path":"predicate/x.json"}]}}"#;
    let filter = [("pack.mcmeta".to_owned(), Resource::bytes(filter.into()))];
    let hides = DataPack::from_source("world".into(), ResourceSource::indexed(filter.into()));
    let error = check(&[&content, &hides]).err().unwrap();
    assert!(error.to_string().contains("minecraft:x"), "{error}");
}
