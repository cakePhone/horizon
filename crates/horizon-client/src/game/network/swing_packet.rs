use super::*;

impl Game<'_> {
    /// The swing of an attack or of a block being broken. It sends Punch only when the item's
    /// Part permits it.
    pub(super) fn remote_swing_packet(&mut self, animation: SwingAnimation) {
        if self.try_swing_hand(self.hand, animation) {
            self.send(horizon_protocol::packets::play::Serverbound::Punch(
                horizon_protocol::packets::Empty,
            ));
        }
    }
}
