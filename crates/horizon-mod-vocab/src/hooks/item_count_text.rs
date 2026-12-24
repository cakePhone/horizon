//! The `item_count_text` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// The count `GuiGraphicsExtractor.itemDecorations` draws in an item's corner, wherever the
    /// game shows one, asked each frame just before it is drawn. `text` arrives holding what the
    /// game would draw (the stack's count, or a caller's own text: a quick craft drag's capped
    /// count, or a mod's `gui_draw_item_with` text) and `color` its ARGB colour (`0xFFFFFFFF`,
    /// white). Replace `text` (legacy `§` codes work, as in vanilla), empty it to hide the count, or
    /// change `color`; an alpha of 0 draws nothing. A caller's own text is the listener's to keep
    /// or change, as a Java mod mixing into `itemCount` would. Not asked when no count shows: a
    /// stack of one with no text of its caller's, or an icon drawn with its count left out.
    /// Client-side.
    #[notes = r##"## Item counts

`item_count_text(stack, text, color)` is asked just before the count in an item's corner is drawn (`GuiGraphicsExtractor.itemDecorations` → `itemCount`): the hotbar, container slots, the carried stack, the recipe book and every other screen that draws item icons through the shared decorations path. `text` starts as vanilla's (`"64"`, or a screen's own text such as the yellow capped count of a quick craft drag) and `color` as white (`0xFFFFFFFF`). Write a shorter text (`"1.2k"`), empty it to hide the count, or change the colour. The text stays right-aligned to the slot's corner as vanilla lays it out.

It is not asked for a stack of one, which shows no count, unless its caller gives text of its own; `item_decorations` can draw one there. A caller's own text (a quick craft drag's, a mod's `gui_draw_item_with`) arrives as `text` too: leave text you don't recognise as it is. With no listener the draw pays one `listened` check, and the hotbar keeps reusing its last drawing; with a listener the hotbar is drawn afresh each frame, so the answer may change over time."##]
    #[hook(
        side = "client",
        contract = "listen",
        scope = "item",
        key = "stack",
        neoforge = "none (vanilla GuiGraphicsExtractor.itemCount; Java mods mix into it)"
    )]
    fn item_count_text(stack: &ItemStack, text: &mut String, color: &mut u32);
}
