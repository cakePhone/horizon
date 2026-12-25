#[derive(Default)]
pub(super) enum StickBlock {
    #[default]
    Free,
    UntilNeutral,
    Screen([f32; 2]),
}

impl StickBlock {
    pub(super) fn blocks(&mut self, axes: [f32; 2], held: bool) -> bool {
        // Polls can miss center between two tilts. A quarter turn or more
        // leaves none of the old direction, unlike easing off a held stick.
        let redirected = matches!(*self, Self::Screen([x, y]) if x * axes[0] + y * axes[1] <= 0.0);
        if !held || redirected {
            *self = Self::Free;
        }
        !matches!(self, Self::Free)
    }
}

#[cfg(test)]
mod tests {
    use super::StickBlock;

    #[test]
    fn inventory_handoff_accepts_a_new_direction_without_a_center_sample() {
        let mut stick = StickBlock::Screen([0.0, 1.0]);
        assert!(stick.blocks([0.0, 1.0], true));
        assert!(stick.blocks([0.01, 0.4], true));
        assert!(!stick.blocks([1.0, 0.0], true));
        assert!(!stick.blocks([0.0, 1.0], true));

        let mut stick = StickBlock::UntilNeutral;
        assert!(stick.blocks([0.0, -1.0], true));
        assert!(!stick.blocks([0.02, 0.0], false));
        assert!(!stick.blocks([0.0, -1.0], true));
    }
}
