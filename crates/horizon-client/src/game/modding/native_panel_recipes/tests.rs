use super::*;

fn approx_width(s: &str) -> f32 {
    s.chars()
        .map(|c| if c == ' ' { 4.0 } else { 6.0 })
        .sum::<f32>()
}

fn test_layout(width_cols: usize, search_y: f32) -> Layout {
    Layout::for_test(width_cols, search_y)
}

fn sprite_well(name: &str, tint: u32, amount: i64, unit: &str) -> ExtraWell {
    let items = horizon_client::items::Items::empty();
    let well = mod_api::RecipeWell::new(
        mod_api::WellIcon::Sprite {
            name: name.into(),
            tint,
        },
        amount,
    )
    .with_unit(unit);
    ExtraWell::new(&items, &well, &|id| id.to_owned(), &approx_width)
}

/// Water and lava keep vanilla's colours, a look's tint wins, anything else is grey.
#[test]
fn a_fluid_has_a_colour() {
    assert_eq!(fluid_tint("minecraft:water", None), 0xFF3F76E4);
    assert_eq!(fluid_tint("minecraft:water", Some(0xFF112233)), 0xFF112233);
    assert_eq!(fluid_tint("mymod:oil", None), 0xFF9A9A9A);
}

/// The results sit in a row after the arrow, numbered after the inputs.
#[test]
fn results_form_a_row_after_the_inputs() {
    let shown = Shown {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![Vec::new(); 4],
        chances: vec![None, Some("25%".into()), None],
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: None,
    };
    let slots = shown.slot_layout(200.0);
    assert_eq!(slots.slot_pos(0), Some((0.0, 0.0)));
    let r0 = slots.slot_pos(1).unwrap();
    let r1 = slots.slot_pos(2).unwrap();
    let r2 = slots.slot_pos(3).unwrap();
    // One has a chance, so they step wide enough for its text.
    assert_eq!((r1.0 - r0.0, r2.0 - r1.0), (CHANCE_STEP, CHANCE_STEP));
    assert_eq!(r0.1, r2.1);
    assert!(slots.action.0 > r2.0);
}

fn fluid(amount: u32) -> Well {
    mod_platform::__private::part_tests::game_thread();
    Well::new(&mod_api::FluidStack::new(
        mod_api::__private::fluid_key("minecraft:water").unwrap(),
        amount,
    ))
}

/// Inputs past the grid continue in rows under it, and the block grows with them.
#[test]
fn inputs_grow_the_grid_downwards() {
    let shown = Shown {
        layout: BrowserLayout::Grid,
        width: 3,
        height: 3,
        slots: vec![Vec::new(); 16],
        chances: vec![None],
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: None,
    };
    let slots = shown.slot_layout(200.0);
    assert_eq!(slots.slot_pos(9), Some((0.0, 3.0 * SLOT)));
    assert_eq!(slots.slot_pos(14), Some((2.0 * SLOT, 4.0 * SLOT)));
    assert!(slots.block_height >= 5.0 * SLOT);
}

/// Wells sit under the slots, inputs before outputs, wrapping to the room; a chance
/// is written under its slot, which the block has room for.
#[test]
fn fluid_wells_sit_under_the_slots() {
    let mut shown = Shown {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![Vec::new(); 2],
        chances: vec![Some("10%".into())],
        fluid_inputs: vec![fluid(1000); 3],
        fluid_outputs: vec![fluid(250)],
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: None,
    };
    let block = shown.slot_layout(200.0).block_height;
    assert!(block >= SLOT + CHANCE_TEXT);
    let wells = shown.well_layout(200.0);
    assert!(wells.fluid_input_pos(0).1 >= block);
    assert!(wells.fluid_output_pos(0).1 > wells.fluid_input_pos(0).1);
    assert_eq!(
        wells.fluid_input_pos(1).0 - wells.fluid_input_pos(0).0,
        FLUID_WELL
    );
    assert_eq!(shown.height(200.0), block + wells.used_height + GAP);
    // Too narrow for three: they wrap.
    let wrapped = shown.well_layout(2.0 * FLUID_WELL);
    assert_eq!(
        wrapped.fluid_input_pos(2),
        (0.0, wrapped.fluid_input_pos(0).1 + SLOT + FLUID_TEXT)
    );
    shown.fluid_inputs.clear();
    shown.fluid_outputs.clear();
    assert_eq!(shown.well_layout(200.0).used_height, 0.0);
}

/// In a panel too narrow for the action beside the results, it goes under
/// them, past their chance line; the block has room for it.
#[test]
fn a_fallback_action_sits_below_the_chance_line() {
    let shown = Shown {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![Vec::new(); 2],
        chances: vec![Some("25%".into())],
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: Some(true),
    };
    let slots = shown.slot_layout(72.0);
    let result = slots.slot_pos(1).unwrap();
    // The chance is written from one pixel under the slot, CHANCE_TEXT tall.
    assert!(
        slots.action.1 >= result.1 + SLOT + CHANCE_TEXT,
        "{:?} under {result:?}",
        slots.action
    );
    assert!(slots.block_height >= slots.action.1 + 12.0);
}

#[test]
fn an_unresolved_fluid_uses_the_unknown_label() {
    mod_platform::__private::initialize().unwrap();
    let handle = mod_api::__private::intern_unresolved_fluid("missing:panel_fluid").unwrap();
    let well = Well::new(&mod_api::FluidStack {
        fluid: mod_api::FluidIdentity::Unresolved(handle),
        amount: 250,
        components: None,
    });
    assert!(well.label.contains("250 mB"));
    assert!(!well.label.contains("Panel Fluid"));
}

/// A well's texts are made once: its amount and its name, which falls back
/// to the prettified path.
#[test]
fn a_well_names_its_fluid_and_amount() {
    mod_platform::__private::part_tests::game_thread();
    let well = Well::new(&mod_api::FluidStack::new(
        mod_api::__private::fluid_key("test:potion").unwrap(),
        250,
    ));
    assert_eq!(well.amount, "250 mB");
    assert_eq!(well.label, "Potion 250 mB");
    assert_eq!(well.tint, 0xFF9A9A9A);
}

/// Too narrow for the wide step, results with chances sit slot to slot and
/// write every other chance a line lower; the block and a fallback action
/// make room for both lines.
#[test]
fn narrow_results_stagger_their_chances() {
    let shown = Shown {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![Vec::new(); 4],
        chances: vec![None, Some("25%".into()), Some("12.5%".into())],
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: Some(true),
    };
    assert_eq!(shown.result_step(100.0, 50.0), (SLOT, 2.0));
    let slots = shown.slot_layout(100.0);
    assert_eq!(
        slots.slot_pos(2).unwrap().0 - slots.slot_pos(1).unwrap().0,
        SLOT
    );
    assert!(slots.action.1 >= slots.slot_pos(3).unwrap().1 + SLOT + 2.0 * CHANCE_TEXT);
    assert!(slots.block_height >= slots.slot_pos(3).unwrap().1 + SLOT + 2.0 * CHANCE_TEXT);
    assert_eq!(shown.result_step(200.0, 50.0), (CHANCE_STEP, 1.0));
}

#[test]
fn wrapped_results_and_action_fit_inside_the_panel() {
    let shown = Shown {
        layout: BrowserLayout::Grid,
        width: 3,
        height: 3,
        slots: vec![Vec::new(); 13],
        chances: vec![None; 4],
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: Some(true),
    };
    for width in [36.0, 54.0, 144.0] {
        let slots = shown.slot_layout(width);
        for i in 9..13 {
            let (x, y) = slots.slot_pos(i).unwrap();
            assert!(x >= 0.0 && x + SLOT <= width);
            assert!(y + SLOT <= slots.action.1);
        }
        assert!(slots.action.0 + 12.0 <= width);
        assert!(slots.action.1 + 12.0 <= slots.block_height);
    }
}

/// Without a chance the results sit slot to slot, as a crafting result does.
#[test]
fn results_without_chances_step_by_a_slot() {
    let shown = Shown {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![Vec::new(); 3],
        chances: vec![None, None],
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: None,
    };
    let slots = shown.slot_layout(200.0);
    assert_eq!(
        slots.slot_pos(2).unwrap().0 - slots.slot_pos(1).unwrap().0,
        SLOT
    );
}

#[test]
fn chance_and_fluid_names_read_well() {
    assert_eq!(chance_text(25.0), "25%");
    assert_eq!(chance_text(12.5), "12.5%");
}

/// Extra wells flow seamlessly after fluid wells (inputs before outputs),
/// wrap to the panel width, and contribute to recipe height.
#[test]
fn extra_wells_flow_after_fluid_wells_and_wrap() {
    let shown = Shown {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![Vec::new(); 2],
        chances: vec![None],
        fluid_inputs: vec![fluid(1000)],
        fluid_outputs: Vec::new(),
        extra_inputs: vec![
            sprite_well("energy", 0xFF00CCFF, 500, "FE"),
            sprite_well("gas", 0xFF88FF44, 250, "mB"),
        ],
        extra_outputs: vec![sprite_well("slag", 0xFFAA8866, 10, "")],
        note: String::new(),
        action: None,
    };
    // Wide enough for 3 wells per row: fluid input 0 + extra inputs 0, 1 share row 0;
    // extra output 0 starts on row 1.
    let wells = shown.well_layout(3.0 * FLUID_WELL);
    assert_eq!(wells.fluid_input_pos(0).0, 0.0);
    assert_eq!(wells.extra_input_pos(0).0, FLUID_WELL);
    assert_eq!(wells.extra_input_pos(1).0, 2.0 * FLUID_WELL);
    assert_eq!(wells.extra_input_pos(0).1, wells.fluid_input_pos(0).1);
    assert_eq!(
        wells.extra_output_pos(0),
        (0.0, wells.fluid_input_pos(0).1 + SLOT + FLUID_TEXT)
    );
    // Narrow (2 per row): extra input 1 wraps to row 1, extra output 0 moves to row 2.
    let narrow = shown.well_layout(2.0 * FLUID_WELL);
    assert_eq!(
        narrow.extra_input_pos(1),
        (0.0, narrow.fluid_input_pos(0).1 + SLOT + FLUID_TEXT)
    );
    assert_eq!(
        narrow.extra_output_pos(0),
        (0.0, narrow.fluid_input_pos(0).1 + 2.0 * (SLOT + FLUID_TEXT))
    );
}

/// 64-bit amounts compact cleanly to fit well width while preserving exact
/// hover values, and zero omits amount/unit text.
#[test]
fn extra_well_amounts_compact_and_preserve_exact_hover() {
    mod_platform::__private::part_tests::game_thread();
    let items = horizon_client::items::Items::empty();

    let zero = mod_api::RecipeWell::new(
        mod_api::WellIcon::Sprite {
            name: "energy".into(),
            tint: 0xFFFFAA00,
        },
        0,
    )
    .with_unit("FE");
    let resolved_zero = ExtraWell::new(&items, &zero, &|id| id.to_owned(), &approx_width);
    assert_eq!(resolved_zero.amount, "");
    assert_eq!(resolved_zero.exact_amount, "");
    assert!(resolved_zero.tooltip_value().is_none());

    let big = mod_api::RecipeWell::new(
        mod_api::WellIcon::Sprite {
            name: "energy".into(),
            tint: 0xFFFFAA00,
        },
        1_500_000,
    )
    .with_unit("FE");
    let resolved_big = ExtraWell::new(&items, &big, &|id| id.to_owned(), &approx_width);
    assert!(
        approx_width(&resolved_big.amount) <= WELL_TEXT_WIDTH,
        "compact amount {:?} should fit in {WELL_TEXT_WIDTH}px",
        resolved_big.amount
    );
    assert_eq!(resolved_big.exact_amount, "1500000 FE");
    assert!(matches!(
        resolved_big.tooltip_value(),
        Some(BrowserTooltip::Text(ref t)) if t == "1500000 FE"
    ));

    // Empty unit defaults to "mB" for WellIcon::Fluid and bare digits for Sprite.
    let fluid_well = mod_api::RecipeWell::new(
        mod_api::WellIcon::Fluid(mod_api::FluidStack::new(
            mod_api::__private::fluid_key("minecraft:water").unwrap(),
            250,
        )),
        250,
    );
    let resolved_fluid = ExtraWell::new(&items, &fluid_well, &|id| id.to_owned(), &approx_width);
    assert_eq!(resolved_fluid.amount, "250 mB");
    assert_eq!(resolved_fluid.exact_amount, "250 mB");
    assert!(matches!(
        resolved_fluid.tooltip_value(),
        Some(BrowserTooltip::Fluid(_))
    ));

    let bare = mod_api::RecipeWell::new(
        mod_api::WellIcon::Sprite {
            name: "chem".into(),
            tint: 0xFF00FF00,
        },
        42,
    );
    let resolved_bare = ExtraWell::new(&items, &bare, &|id| id.to_owned(), &approx_width);
    assert_eq!(resolved_bare.amount, "42");
    assert_eq!(resolved_bare.exact_amount, "42");

    // Custom tooltip overrides icon default.
    let custom = fluid_well.with_tooltip(vec![
        mod_api::Text::literal("Hydrogen"),
        mod_api::Text::literal("250 mB"),
    ]);
    let resolved_custom = ExtraWell::new(&items, &custom, &|id| id.to_owned(), &approx_width);
    assert!(matches!(
        resolved_custom.tooltip_value(),
        Some(BrowserTooltip::Lines(ref lines)) if lines.len() == 2
    ));
}

/// Hover hit-testing shares viewport clipping, indexes extra wells after
/// kept slots and results, distinguishes item vs non-item extra wells, and
/// splits tall single recipes across overlapping vertical slices.
#[test]
fn hover_indexing_and_tall_recipe_slicing() {
    mod_platform::__private::part_tests::install_parts_fixture(&[]).unwrap();
    mod_api::__private::resolve_items(["minecraft:stone"]).unwrap();
    let stone = BrowserStack {
        item: mod_api::__private::item_key("minecraft:stone").unwrap(),
        count: 1,
        components: String::new(),
    };
    let stone_item = ItemStack {
        stack_id: horizon_core::provenance::StackId::NONE,
        item: "minecraft:stone".into(),
        count: 1,
        damage: 0,
        extra: None,
    };
    let resolved_item_well = ExtraWell {
        icon: ExtraWellIcon::Item(Some((stone.clone(), stone_item.clone()))),
        amount: "1".into(),
        exact_amount: "1".into(),
        tooltip: Vec::new(),
        label: "Stone 1".into(),
    };
    let unresolved_item_well = ExtraWell {
        icon: ExtraWellIcon::Item(None),
        amount: "1".into(),
        exact_amount: "1".into(),
        tooltip: Vec::new(),
        label: "1".into(),
    };
    let shown = Shown {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![
            vec![(stone.clone(), stone_item.clone())],
            vec![(stone.clone(), stone_item)],
        ],
        chances: vec![None],
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: vec![
            resolved_item_well,
            unresolved_item_well,
            sprite_well("energy", 0xFF00CCFF, 1000, "FE"),
        ],
        extra_outputs: vec![sprite_well("gas", 0xFF88FF44, 50, "mB")],
        note: String::new(),
        action: None,
    };
    let pages = Pages {
        title: "Test".into(),
        tabs: Vec::new(),
        tab: 0,
        tab_anchor: 0,
        recipes: vec![shown],
        page: 0,
        since: Instant::now(),
        cache: RefCell::new(None),
    };

    // Tall enough viewport: 1 slice, all wells visible.
    let layout = test_layout(8, 220.0);
    let cached = pages.cached(&layout);
    assert_eq!(cached.slices.len(), 1);
    let top = cached.top;
    let wells = pages.recipes[0].well_layout(layout.width());
    drop(cached);

    // Input slot = 0, result slot = 1, extra inputs = 2, 3, 4, extra output = 5.
    let (ex0_x, ex0_y) = wells.extra_input_pos(0);
    match pages.hover_at(&layout, (ex0_x + 4.0, top + ex0_y + 4.0)) {
        Some(RecipeHover::ExtraWell {
            recipe: 0,
            slot: 2,
            well,
        }) => {
            assert!(well.clickable());
            assert_eq!(well.click_stack(), Some(stone.clone()));
            assert!(well.pointed_stack().is_some());
        }
        _ => panic!("expected resolved item extra input well at slot 2"),
    }

    // Unresolved item extra well (index 3) is non-clickable and has no pointed stack.
    let (ex1_x, ex1_y) = wells.extra_input_pos(1);
    match pages.hover_at(&layout, (ex1_x + 4.0, top + ex1_y + 4.0)) {
        Some(RecipeHover::ExtraWell {
            recipe: 0,
            slot: 3,
            well,
        }) => {
            assert!(!well.clickable());
            assert!(well.pointed_stack().is_none());
        }
        _ => panic!("expected unresolved item extra input well at slot 3"),
    }

    // Non-item sprite extra input well (index 4) is clickable with stack = None.
    let (ex2_x, ex2_y) = wells.extra_input_pos(2);
    match pages.hover_at(&layout, (ex2_x + 4.0, top + ex2_y + 4.0)) {
        Some(RecipeHover::ExtraWell {
            recipe: 0,
            slot: 4,
            well,
        }) => {
            assert!(well.clickable());
            assert_eq!(well.click_stack(), None);
            assert!(well.pointed_stack().is_none());
        }
        _ => panic!("expected sprite extra input well at slot 4"),
    }

    // Extra output well (index 5).
    let (out0_x, out0_y) = wells.extra_output_pos(0);
    match pages.hover_at(&layout, (out0_x + 4.0, top + out0_y + 4.0)) {
        Some(RecipeHover::ExtraWell {
            recipe: 0,
            slot: 5,
            well,
        }) => {
            assert!(well.clickable());
            assert_eq!(well.click_stack(), None);
        }
        _ => panic!("expected sprite extra output well at slot 5"),
    }

    // A 30-pixel viewport must show each icon and amount together on some page.
    let tight = test_layout(3, 20.0 + TITLE + 30.0 + 4.0);
    let wells = pages.recipes[0].well_layout(tight.width());
    let slices = pages.cached(&tight);
    for i in 0..3 {
        let y = wells.extra_input_pos(i).1;
        assert!(
            slices
                .slices
                .iter()
                .any(|slice| { slice.offset <= y && y + SLOT + FLUID_TEXT <= slice.offset + 30.0 })
        );
    }
    drop(slices);

    // Short viewport forces vertical slicing and clips hover outside viewport.
    let short = test_layout(3, 92.0);
    let cached_short = pages.cached(&short);
    assert!(
        cached_short.slices.len() >= 2,
        "tall recipe should split across overlapping vertical slices"
    );
    assert!(cached_short.slices[1].offset > 0.0);
    let bottom = cached_short.bottom;
    drop(cached_short);
    // Pointer below the viewport (over the search box) must not hit anything.
    assert!(pages.hover_at(&short, (4.0, bottom + 2.0)).is_none());
}

/// A page's recipe is cut to 9 x 9 and 81 slots; one with fewer slots than cells keeps its count,
/// so a click still reports results after the slots the mod gave.
#[test]
fn a_recipe_page_keeps_grids_up_to_nine_by_nine() {
    let view = |side, slots| BrowserRecipe {
        layout: BrowserLayout::Grid,
        width: side,
        height: side,
        slots: vec![Vec::new(); slots],
        results: Vec::new(),
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: None,
    };
    let page = RecipePage::new(
        "Grid",
        Vec::new(),
        0,
        vec![view(9, 81), view(12, 144), view(3, 1)],
    )
    .unwrap();
    let seen: Vec<_> = page
        .recipes
        .iter()
        .map(|r| (r.width, r.height, r.slots.len()))
        .collect();
    assert_eq!(seen, [(9, 9, 81), (9, 9, 81), (3, 3, 1)]);
}

/// Every cell of a 9 x 9 grid is inside the panel and is the one its middle hits, with 18 px cells
/// where they fit and smaller ones in a narrower panel.
#[test]
fn a_nine_by_nine_grid_fits_and_hits_its_cells() {
    mod_platform::__private::part_tests::install_parts_fixture(&[]).unwrap();
    mod_api::__private::resolve_items(["minecraft:stone"]).unwrap();
    let stone = BrowserStack {
        item: mod_api::__private::item_key("minecraft:stone").unwrap(),
        count: 1,
        components: String::new(),
    };
    let pages = Pages {
        title: "Grid".into(),
        tabs: Vec::new(),
        tab: 0,
        tab_anchor: 0,
        recipes: vec![Shown {
            layout: BrowserLayout::Grid,
            width: 9,
            height: 9,
            slots: vec![vec![(stone, ItemStack::new("minecraft:stone", 1))]; 82],
            chances: vec![None],
            fluid_inputs: Vec::new(),
            fluid_outputs: Vec::new(),
            extra_inputs: Vec::new(),
            extra_outputs: Vec::new(),
            note: String::new(),
            action: None,
        }],
        page: 0,
        since: Instant::now(),
        cache: RefCell::new(None),
    };
    for (columns, side) in [(12, 18.0), (9, 18.0), (5, 10.0)] {
        let layout = test_layout(columns, 400.0);
        let top = pages.cached(&layout).top;
        let slots = pages.recipes[0].slot_layout(layout.width());
        for k in 0..82 {
            let (x, y) = slots.slot_pos(k).unwrap();
            let size = if k < 81 { side } else { 18.0 };
            assert!(x + size <= layout.width(), "slot {k} of {columns} columns");
            let middle = (layout.grid.0 + x + size / 2.0, top + y + size / 2.0);
            assert!(
                matches!(pages.hover_at(&layout, middle), Some(RecipeHover::Slot { slot, .. }) if slot == k),
                "slot {k} of {columns} columns"
            );
        }
    }
}

fn dummy_stack() -> BrowserStack {
    BrowserStack {
        item: mod_api::__private::item_key("minecraft:stone").unwrap(),
        count: 1,
        components: String::new(),
    }
}

fn dummy_view(results: usize) -> BrowserRecipe {
    BrowserRecipe {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![Vec::new()],
        results: (0..results)
            .map(|_| BrowserResult {
                stacks: Vec::new(),
                chance: None,
            })
            .collect(),
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action: None,
    }
}

fn shown_results(n: usize, chance: Option<&str>, action: Option<bool>) -> Shown {
    Shown {
        layout: BrowserLayout::Single,
        width: 1,
        height: 1,
        slots: vec![Vec::new(); 1 + n],
        chances: vec![chance.map(str::to_owned); n],
        fluid_inputs: Vec::new(),
        fluid_outputs: Vec::new(),
        extra_inputs: Vec::new(),
        extra_outputs: Vec::new(),
        note: String::new(),
        action,
    }
}

/// RecipePage keeps 64 tabs and 12 results, cutting the 65th tab and 13th result.
#[test]
fn a_recipe_page_keeps_sixty_four_tabs_and_twelve_results() {
    mod_platform::__private::part_tests::install_parts_fixture(&[]).unwrap();
    mod_api::__private::resolve_items(["minecraft:stone"]).unwrap();
    let tabs = vec![dummy_stack(); 65];
    let page = RecipePage::new("Cats", tabs, 40, vec![dummy_view(13)]).unwrap();
    assert_eq!(page.tabs.len(), 64);
    assert_eq!(page.tab, 40);
    assert_eq!(page.recipes[0].results.len(), 12);
}

/// Twenty tabs wrap onto a second row, and recipes start below the last tab row.
#[test]
fn twenty_tabs_wrap_and_recipes_start_below_them() {
    mod_platform::__private::part_tests::install_parts_fixture(&[]).unwrap();
    mod_api::__private::resolve_items(["minecraft:stone"]).unwrap();
    let stack = dummy_stack();
    let pages = Pages {
        title: "Tabs".into(),
        tabs: vec![(stack, None); 20],
        tab: 0,
        tab_anchor: 0,
        recipes: vec![shown_results(1, None, None)],
        page: 0,
        since: Instant::now(),
        cache: RefCell::new(None),
    };
    let layout = test_layout(9, 400.0);
    let places = tab_page(&pages, &layout).places;
    assert_eq!(places.len(), 20);
    let per_row = ((layout.width() / TAB).floor() as usize).max(1);
    assert!(per_row < 20, "nine columns must wrap twenty tabs");
    assert_eq!(places[0].1, places[per_row - 1].1);
    assert!(places[per_row].1 > places[0].1);
    let last = places.last().unwrap();
    assert_eq!(recipes_top(&pages, &layout), last.1 + TAB + 3.0);

    let mut pages = pages;
    pages.tabs.resize(64, (dummy_stack(), None));
    pages.recipes[0].slots[1].push((dummy_stack(), ItemStack::new("minecraft:stone", 1)));
    let layout = test_layout(5, 214.0);
    for _ in 0..64 {
        let view = tab_page(&pages, &layout);
        if view.first + view.places.len() == 64 {
            break;
        }
        pages.tab_anchor = view.next.unwrap().1;
    }
    let view = tab_page(&pages, &layout);
    assert_eq!(view.first + view.places.len(), 64);
    assert_eq!(view.next.unwrap().1, 0);
    assert!(matches!(
        pages.hover_at(&layout, (59.0, view.bottom + 9.0)),
        Some(RecipeHover::Slot { slot: 1, .. })
    ));
}

/// Results past the panel width wrap onto a second row under the first result,
/// slot indices continue, and the block holds every row so wells and the note
/// start below the last row.
#[test]
fn results_wrap_under_the_first_result_and_grow_the_block() {
    let mut shown = shown_results(8, None, None);
    shown.note = "n".into();
    shown.fluid_inputs = vec![fluid(1000)];
    let room = 90.0;
    let slots = shown.slot_layout(room);
    let first = slots.slot_pos(1).unwrap();
    assert_eq!(first, (50.0, 0.0));
    for j in 0..8 {
        assert_eq!(
            slots.slot_pos(1 + j),
            Some((50.0 + (j % 2) as f32 * 18.0, (j / 2) as f32 * 18.0))
        );
    }
    let last = slots.slot_pos(8).unwrap();
    assert!(slots.block_height >= last.1 + SLOT);
    let wells = shown.well_layout(room);
    assert!(wells.fluid_input_pos(0).1 >= slots.block_height);
    assert!(shown.height(room) >= slots.block_height + wells.used_height + 11.0);
}

/// On a narrow panel, wrapped chance text staggers and the action sits under
/// the last row without overlapping a result.
#[test]
fn narrow_wrapped_chances_stagger_and_the_action_sits_under_the_last_row() {
    let shown = shown_results(12, Some("25%"), Some(true));
    let room = 90.0;
    let slots = shown.slot_layout(room);
    assert!(slots.chance_lines >= 1.0);
    let first = slots.slot_pos(1).unwrap();
    let last = slots.slot_pos(12).unwrap();
    assert!(last.1 > first.1, "twelve results wrap on a 90 px panel");
    assert_eq!(slots.slot_pos(1 + slots.result_columns).unwrap().0, first.0);
    if slots.chance_lines > 1.0 {
        assert!(slots.block_height >= last.1 + SLOT + 2.0 * CHANCE_TEXT);
    }
    assert!(slots.action.1 >= last.1 + SLOT);
    for k in 1..=12 {
        let (x, y) = slots.slot_pos(k).unwrap();
        let overlap = slots.action.0 < x + SLOT
            && slots.action.0 + 12.0 > x
            && slots.action.1 < y + SLOT
            && slots.action.1 + 12.0 > y;
        assert!(!overlap, "action overlaps result {k}");
    }
    assert!(slots.action.0 + 12.0 <= room);
    assert!(slots.block_height >= slots.action.1 + 12.0);
}

/// `RecipePage::new` keeps a list past the old 256 cap, and the whole new cap.
#[test]
fn a_recipe_page_keeps_lists_past_the_old_cap_and_at_the_new_one() {
    mod_platform::__private::part_tests::install_parts_fixture(&[]).unwrap();
    mod_api::__private::resolve_items(["minecraft:stone"]).unwrap();
    let page = RecipePage::new("Uses", Vec::new(), 0, vec![dummy_view(1); 257]).unwrap();
    assert_eq!(
        page.recipes.len(),
        257,
        "257 recipes must not be cut to the old 256 cap"
    );
    let page = RecipePage::new("Uses", Vec::new(), 0, vec![dummy_view(1); 4096]).unwrap();
    assert_eq!(
        page.recipes.len(),
        4096,
        "the new cap of 4096 recipes is kept in full"
    );
}

/// A list past the new recipe cap still truncates to exactly that cap.
#[test]
fn a_recipe_page_truncates_past_the_new_cap() {
    mod_platform::__private::part_tests::install_parts_fixture(&[]).unwrap();
    mod_api::__private::resolve_items(["minecraft:stone"]).unwrap();
    let page = RecipePage::new("Uses", Vec::new(), 0, vec![dummy_view(1); 4097]).unwrap();
    assert_eq!(page.recipes.len(), 4096);
}

/// Paging a recipe list past 256 keeps the later pages' first indices, so
/// `PanelEvent::Page` reports an index past the old cap.
#[test]
fn paging_recipes_past_the_old_cap_reports_the_later_first_index() {
    mod_platform::__private::part_tests::install_parts_fixture(&[]).unwrap();
    mod_api::__private::resolve_items(["minecraft:stone"]).unwrap();
    let page = RecipePage::new("Uses", Vec::new(), 0, vec![dummy_view(1); 300]).unwrap();
    assert_eq!(page.recipes.len(), 300);
    let items = horizon_client::items::Items::empty();
    let mut pages = Pages::new(&items, &page, None, |id| id.to_owned(), approx_width);
    // The layout leaves 48 pixels under the title, and each dummy recipe
    // is 24 tall (an 18-pixel slot plus the 6-pixel gap), so exactly two
    // sit on a page: page 129 is the first starting past the old 256 cap,
    // at recipe 258.
    let layout = test_layout(4, 90.0);
    // Pressing the forward arrow onto that page emits PanelEvent::Page
    // with its first recipe index, not the page number.
    pages.page = 128;
    let forward = layout.arrows()[1];
    let event = Game::page_press(&mut pages, &layout, (forward.0 + 1.0, forward.1 + 1.0))
        .expect("the forward arrow turns the page");
    assert_eq!(pages.page, 129);
    assert_eq!(event, BrowserEvent::Page(258));
    let cached = pages.cached(&layout);
    assert_eq!(
        cached.slices.last().map(|slice| slice.end),
        Some(300),
        "the last page still covers the recipes the old cap would have dropped"
    );
}

/// A late page counter fits between the arrows of a narrow panel: the full
/// `page/pages` gives way to the page alone, and to nothing when even that
/// is wider than the room the arrows leave.
#[test]
fn a_late_page_counter_fits_between_the_arrows() {
    // Four columns leave 48 GUI pixels between the 12-pixel arrows; the
    // default font draws `3276/3277` about 54 wide.
    assert_eq!(page_counter(3275, 3277, 48.0, approx_width), "3276");
    assert_eq!(page_counter(0, 3277, 48.0, approx_width), "1/3277");
    assert_eq!(page_counter(3275, 3277, 12.0, approx_width), "");
}
