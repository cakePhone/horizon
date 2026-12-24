//! macOS's App Nap, which would slow a game nobody looks at to a crawl.
//!
//! With no window on screen (covered by others, hidden, minimised, or an `--offscreen` game that
//! never shows one) and no sound playing, macOS puts an app to "nap": its process drops to the
//! lowest priority (4), its CPU and disk use are throttled and its timers fire late, a frame's
//! sleep of milliseconds taking seconds. The game doesn't stop then, though: its server thread
//! ticks the world, for LAN guests too, and `horizon-ctl` and the harnesses wait on its loop.
//!
//! An `NSProcessInfo` activity is how an app says it is doing something the user asked for. What
//! a game out of sight costs stays the game's own choice (its frame limits and pausing).
#![cfg(target_os = "macos")]

use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};

/// Keeps App Nap away until the process ends. The Mac itself may still go to sleep when idle:
/// this holds the app awake, not the computer or its display.
pub(in crate::game) fn keep_away() {
    let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &NSString::from_str("Minecraft worlds keep ticking while the window is out of sight"),
    );
    // The activity ends when its token is ended or freed; the game never wants that.
    std::mem::forget(activity);
}
