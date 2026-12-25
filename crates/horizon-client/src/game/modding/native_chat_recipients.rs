//! The receivers a mod keeps a public chat line from (`chat_recipient`), and the targets a
//! mod keeps a whisper from (`whisper_recipient`), asked before the hub delivers.
use super::Game;

impl Game<'_> {
    /// The placed players (here and in the other regions) a mod keeps `sender`'s (`name`) public line `message` from: each is
    /// asked once (`native_chat_recipient`), in the hub's order. Empty, asking nobody, when no
    /// mod listens.
    pub(in crate::game) fn chat_hidden_from(
        &mut self,
        sender: u128,
        name: &str,
        message: &str,
    ) -> Vec<u128> {
        if !mod_api::__private::listened(mod_api::HookId::ChatRecipient) {
            return Vec::new();
        }
        let Some(host) = self.lan.as_ref() else {
            return Vec::new();
        };
        // The players in the server's other regions get the line too (`RegionChat`), so the mods are asked of them.
        let receivers: Vec<u128> = host
            .hub
            .guests
            .iter()
            .filter(|g| g.placed)
            .map(|g| g.uuid)
            .chain(host.hub.roster_other_uuids())
            .collect();
        receivers
            .into_iter()
            .filter(|&recipient| {
                let mut hidden = false;
                self.native_chat_recipient(sender, name, message, recipient, &mut hidden);
                hidden
            })
            .collect()
    }

    /// The whisper targets a mod keeps `sender`'s (`name`) line `message` from: each is asked
    /// once (`native_whisper_recipient`). Empty, asking nobody, when no mod listens. The
    /// sender's turn may be active (a guest packet or command runs as them).
    pub(in crate::game) fn whisper_hidden_from(
        &mut self,
        sender: u128,
        name: &str,
        message: &str,
        targets: &[u128],
    ) -> Vec<u128> {
        if !mod_api::__private::listened(mod_api::HookId::WhisperRecipient) {
            return Vec::new();
        }
        targets
            .iter()
            .copied()
            .filter(|&recipient| {
                let mut hidden = false;
                self.native_whisper_recipient(sender, name, message, recipient, &mut hidden);
                hidden
            })
            .collect()
    }
}
