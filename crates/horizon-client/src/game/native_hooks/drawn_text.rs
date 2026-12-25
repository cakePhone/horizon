use super::*;
use horizon_client::text::Text;
use mod_api::DrawnTextKind;

impl Game<'_> {
    /// Just before the Tab list, the sidebar or a text display draws `text`: the mods may
    /// replace it. Client-side.
    pub(in crate::game) fn native_drawn_text(&self, call: mod_api::__private::DrawnTextCall<'_>) {
        self.fire_drawn_text(call);
    }

    /// `text` after the `drawn_text` listeners. It keeps its engine form unless one changes it.
    /// Callers check `listened` first.
    pub(in crate::game) fn drawn_text(&self, kind: DrawnTextKind, text: &mut Text) {
        let Ok(before) = horizon_client_lib::api_text::to_api(text) else {
            return;
        };
        let mut after = before.clone();
        self.native_drawn_text(mod_api::__private::DrawnTextCall {
            kind,
            text: &mut after,
        });
        if after != before
            && let Ok(replaced) = horizon_client_lib::api_text::to_engine(&after)
        {
            *text = replaced;
        }
    }
}
