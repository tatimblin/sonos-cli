//! Helpers shared by unit tests across modules.

use sonos_sdk::CurrentTrack;

/// Build a `CurrentTrack` by filling in an empty one.
///
/// `CurrentTrack` is `#[non_exhaustive]`, so tests outside sonos-sdk cannot use a
/// struct literal, not even one ending in `..CurrentTrack::new()`.
pub(crate) fn track(fill: impl FnOnce(&mut CurrentTrack)) -> CurrentTrack {
    let mut track = CurrentTrack::new();
    fill(&mut track);
    track
}
