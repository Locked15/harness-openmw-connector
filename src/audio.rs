pub use harness_core::audio::Capture;

/// Extra focus gate for the macOS host. Other hosts rely on the game input heartbeat.
pub fn game_active() -> bool {
    #[cfg(all(feature = "microphone", target_os = "macos"))]
    {
        unsafe extern "C" {
            fn harness_game_active() -> bool;
        }
        // SAFETY: this is called only by the main loop, with no external pointers.
        unsafe { harness_game_active() }
    }
    #[cfg(not(all(feature = "microphone", target_os = "macos")))]
    true
}
