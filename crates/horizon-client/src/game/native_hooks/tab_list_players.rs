use super::*;

impl Game<'_> {
    pub(in crate::game) fn native_tab_list_players(
        &self,
        entries: &mut Vec<mod_api::TabListPlayer>,
    ) {
        self.fire_tab_list_players(entries);
    }
}
