//! The lines `/say`, `/me` (SayCommand, EmoteCommands) and `/msg` (MsgCommand)
//! send beyond the command source's own feedback (`Game::cmd_say`).
use super::{Arg, Context, Game, R, Target};
use horizon_client::text::{self, Text};

impl Game<'_> {
    /// `SayCommand.register` and `EmoteCommands`: an unsigned announcement or
    /// emote from the source's display name, to every player and logged.
    pub(super) fn say_emote_lines(&mut self, id: &str, ctx: &Context) -> R<i32> {
        let raw = match ctx.get(if id == "me" { "action" } else { "message" }) {
            Some(Arg::Str(s)) => s.clone(),
            _ => String::new(),
        };
        let message = self.expand_selectors(&raw);
        let name = self.source_display_name();
        // A player's command whose output is captured (a function, `execute …
        // run say`, the command harness) gets the announcement with that
        // output, in order; everyone else gets the broadcast.
        let captured_for = self.chat_capture.as_ref().and(self.lan_acting);
        // SayCommand and EmoteCommands broadcast independently of the command
        // source's feedback: to every player, and logged.
        let (chat_type, key) = if id == "say" {
            ("say_command", "chat.type.announcement")
        } else {
            ("emote_command", "chat.type.emote")
        };
        let hidden = if self.lan.is_some() {
            let sender = self.source_chat_sender();
            self.chat_hidden_from(sender, &name.plain(), &message.plain())
        } else {
            Vec::new()
        };
        let line = self
            .lan
            .as_ref()
            .and_then(|host| {
                use horizon_client::lan::data::component_nbt;
                let bound =
                    host.hub
                        .bind_chat_type(chat_type, component_nbt(&name.component_view()), None);
                host.hub.broadcast_source_chat(
                    &bound,
                    component_nbt(&message.component_view()),
                    captured_for,
                    &hidden,
                );
                host.hub
                    .sync_data()
                    .pack_chat(&bound, || message.component())
            })
            .unwrap_or_else(|| Text::translate(key, &[name, message]));
        if self.lan.is_some() && self.is_dedicated_server() {
            self.lan_log_event(horizon_client::lan::hub::HostEvent::Chat {
                line: line.plain(),
                secure: false,
            });
        }
        if self.lan.is_some() && self.chat_capture.is_some() {
            // The broadcast skipped the acting player: their copy goes with
            // the captured output, unless `chat_recipient` hid the line from
            // them. Without one (the console), the broadcast reached everyone
            // and the console logged it above.
            let acting_hidden = self
                .lan_acting_uuid
                .is_some_and(|uuid| hidden.contains(&uuid))
                || captured_for.is_some_and(|conn| {
                    self.lan.as_ref().is_some_and(|host| {
                        host.hub
                            .guests
                            .iter()
                            .any(|g| g.conn == conn && hidden.contains(&g.uuid))
                    })
                });
            if captured_for.is_some()
                && !acting_hidden
                && let Some(capture) = self.chat_capture.as_mut()
            {
                capture.push(line);
            }
            return Ok(1);
        }
        self.player_message(line);
        Ok(1)
    }

    /// `MsgCommand.sendMessage`: the outgoing line to the source and the
    /// incoming line to each target player.
    pub(super) fn whisper_lines(&mut self, ctx: &Context) -> R<i32> {
        let raw = match ctx.get("message") {
            Some(Arg::Str(s)) => s.clone(),
            _ => String::new(),
        };
        let message = self.expand_selectors(&raw);
        let name = self.source_display_name();
        let targets = self.entities(ctx, "targets", true)?;
        // MsgCommand.sendMessage: a player source (the guest acting, or the one `execute as`
        // names) whispers as itself; any other source (the console, a command block, a mob
        // under `execute as`) is told the outgoing lines and its targets get the incoming one.
        if let Some(sender) = self.source_entity().and_then(|t| self.target_guest(t)) {
            let conn = self
                .lan
                .as_ref()
                .and_then(|host| host.hub.guests.get(sender))
                .map(|guest| guest.conn);
            let capture = self.cmds.record_own_chat
                && conn.is_some()
                && conn == self.lan_acting
                && self.chat_capture.is_some();
            // `Hub::send_disguised` gives lines only to players who show chat; the captured
            // copies must not bring them back as command feedback.
            let shows_chat = self.lan.as_ref().is_some_and(|host| {
                host.hub
                    .guests
                    .get(sender)
                    .is_some_and(|g| g.info.chat_visibility == 0)
            });
            let capture = capture && shows_chat;
            let guest_targets: Vec<(usize, Text)> = targets
                .iter()
                .filter_map(|&t| Some((self.target_guest(t)?, self.target_name(t))))
                .collect();
            let guests: Vec<usize> = guest_targets.iter().map(|(index, _)| *index).collect();
            // Hook-only preparation is gated on a listener: with none, nothing
            // is cloned or rendered for a hook nobody hears.
            let hidden = if mod_api::__private::listened(mod_api::HookId::WhisperRecipient) {
                let (sender_uuid, sender_name, target_uuids) = self
                    .lan
                    .as_ref()
                    .map(|host| {
                        let guest = &host.hub.guests[sender];
                        let uuids: Vec<u128> = guests
                            .iter()
                            .filter_map(|&t| host.hub.guests.get(t).map(|g| g.uuid))
                            .collect();
                        (guest.uuid, guest.name.clone(), uuids)
                    })
                    .unwrap_or((0, String::new(), Vec::new()));
                self.whisper_hidden_from(sender_uuid, &sender_name, &message.plain(), &target_uuids)
            } else {
                Vec::new()
            };
            let sender_hidden = self
                .lan
                .as_ref()
                .and_then(|host| host.hub.guests.get(sender))
                .is_some_and(|guest| hidden.contains(&guest.uuid));
            // Read after the hook: a listener may set or clear the sender's
            // whisper mask and answer continue, and the captured self copy
            // must follow the same post-hook mask the hub delivery reads.
            let hides_self = self
                .lan
                .as_ref()
                .is_some_and(|host| host.hub.hides_whisper(sender));
            if let Some(host) = self.lan.as_mut() {
                let plain = Text::literal(message.plain());
                if let Some(conn) = conn.filter(|_| capture) {
                    host.hub
                        .whisper_captured(sender, &guests, None, &plain, false, conn, &hidden);
                } else {
                    host.hub
                        .whisper(sender, &guests, None, &plain, false, &hidden);
                }
            }
            if capture {
                use horizon_client::lan::data::component_nbt;
                let mut lines = Vec::new();
                for (index, display) in guest_targets {
                    let line = self
                        .lan
                        .as_ref()
                        .and_then(|host| {
                            let bound = host.hub.bind_chat_type(
                                "msg_command_outgoing",
                                component_nbt(&name.component_view()),
                                Some(component_nbt(&display.component_view())),
                            );
                            host.hub
                                .sync_data()
                                .pack_chat(&bound, || message.component())
                        })
                        .unwrap_or_else(|| {
                            Text::translate(
                                "commands.message.display.outgoing",
                                &[display, message.clone()],
                            )
                            .with_color(text::GRAY)
                            .italic()
                        });
                    lines.push(line);
                    if index == sender && !hides_self && !sender_hidden {
                        let line = self
                            .lan
                            .as_ref()
                            .and_then(|host| {
                                let bound = host.hub.bind_chat_type(
                                    "msg_command_incoming",
                                    component_nbt(&name.component_view()),
                                    None,
                                );
                                host.hub
                                    .sync_data()
                                    .pack_chat(&bound, || message.component())
                            })
                            .unwrap_or_else(|| {
                                Text::translate(
                                    "commands.message.display.incoming",
                                    &[name.clone(), message.clone()],
                                )
                                .with_color(text::GRAY)
                                .italic()
                            });
                        lines.push(line);
                    }
                }
                if let Some(capture) = self.chat_capture.as_mut() {
                    capture.extend(lines);
                }
            }
            return Ok(targets.len() as i32);
        }
        if !self.source_entity().is_some_and(Target::is_player) {
            // A whisper another region forwarded for the player who typed it
            // there is still player-to-player: its source entity is not in
            // this game, so the sender's UUID travels with the command
            // (`RemoteSource::uuid`) and the hook is asked here for the
            // targets this game holds. Console and command-block sources
            // carry no UUID and are not asked.
            let forwarded = mod_api::__private::listened(mod_api::HookId::WhisperRecipient)
                .then(|| {
                    self.regions
                        .remote_source
                        .as_ref()
                        .and_then(|remote| remote.uuid.zip(remote.name.clone()))
                })
                .flatten();
            let hidden = match forwarded {
                Some((sender_uuid, sender_name)) => {
                    let target_uuids: Vec<u128> = targets
                        .iter()
                        .filter_map(|&t| self.target_guest(t))
                        .filter_map(|index| {
                            self.lan
                                .as_ref()
                                .and_then(|host| host.hub.guests.get(index))
                                .map(|guest| guest.uuid)
                        })
                        .collect();
                    self.whisper_hidden_from(
                        sender_uuid,
                        &sender_name,
                        &message.plain(),
                        &target_uuids,
                    )
                }
                _ => Vec::new(),
            };
            return Ok(self.whisper_from_source(&targets, &name, &message, &hidden));
        }
        let hidden = if mod_api::__private::listened(mod_api::HookId::WhisperRecipient) {
            let sender_uuid = self.source_chat_sender();
            let sender_name = name.plain();
            let target_uuids: Vec<u128> = targets
                .iter()
                .filter_map(|&t| match t {
                    Target::Guest(conn) => self
                        .lan
                        .as_ref()
                        .and_then(|host| host.hub.guests.iter().find(|g| g.conn == conn))
                        .map(|g| g.uuid),
                    Target::Player => Some(self.acting_chat_sender()),
                    _ => None,
                })
                .collect();
            self.whisper_hidden_from(sender_uuid, &sender_name, &message.plain(), &target_uuids)
        } else {
            Vec::new()
        };
        for t in &targets {
            let target = self.target_name(*t);
            self.system_message(
                Text::translate(
                    "commands.message.display.outgoing",
                    &[target, message.clone()],
                )
                .with_color(text::GRAY)
                .italic(),
            );
            let incoming = Text::translate(
                "commands.message.display.incoming",
                &[name.clone(), message.clone()],
            )
            .with_color(text::GRAY)
            .italic();
            // A guest target hears it on its own connection; the player in
            // place (`Target::Player`, the guest whose turn it is included)
            // gets it with its command's output, as `MsgCommand` sends it to
            // the source and to the target.
            let conn = match *t {
                Target::Guest(conn) => Some(conn),
                _ => None,
            };
            let Some(conn) = conn else {
                if hidden.contains(&self.acting_chat_sender()) {
                    continue;
                }
                self.player_message(incoming);
                continue;
            };
            if let Some(host) = &self.lan {
                use horizon_client::lan::data::component_nbt;
                if let Some(k) = host.hub.guests.iter().position(|g| g.conn == conn) {
                    // A guest who hid whispers (`player_hide_messages`), or whom
                    // `whisper_recipient` kept this sender's line from, is not sent
                    // the host player's either.
                    if host.hub.lan.shared.hides_line(
                        host.hub.guests[k].uuid,
                        horizon_client::lan::SystemLine::Whisper,
                    ) || hidden.contains(&host.hub.guests[k].uuid)
                    {
                        continue;
                    }
                    host.hub.send_source_chat(
                        k,
                        "msg_command_incoming",
                        component_nbt(&name.component()),
                        None,
                        component_nbt(&message.component()),
                    );
                }
            }
        }
        Ok(targets.len() as i32)
    }
}
