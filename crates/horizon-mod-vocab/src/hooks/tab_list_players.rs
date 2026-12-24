//! The `tab_list_players` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// Who the Tab overlay lists, and in what order, asked while the list is held up. `entries`
    /// holds every listed player in vanilla's order, before the cut to 80. Reorder them or take
    /// some out: the rows, faces and narration follow. An entry you add, or repeat, is ignored,
    /// and its other fields are only read. `client_tab_list` still reads vanilla's list.
    /// Client-side.
    #[hook(side = "client", contract = "collect", out = "entries")]
    fn tab_list_players();
}
