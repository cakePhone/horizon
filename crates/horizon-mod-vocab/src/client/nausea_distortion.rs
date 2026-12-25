/// One of the two things Nausea does to the view, asked about in `nausea_distortion_pre`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
#[derive(horizon_mod_api_macros::Wire)]
pub enum NauseaDistortion {
    /// The spin and stretch of the level, at Distortion Effects above 0%.
    Spin,
    /// The green swirl over the screen, at Distortion Effects below 100%.
    Overlay,
}
