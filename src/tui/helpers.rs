//! Shared data helpers for TUI screens — extract common patterns into reusable functions.

use sonos_sdk::CurrentTrack;

/// Extract track title and artist as a "title — artist" string.
/// Returns `None` if the track is empty, missing, or has neither field.
pub fn track_summary(track: &Option<CurrentTrack>) -> Option<String> {
    track.as_ref().filter(|t| !t.is_empty()).and_then(|t| {
        let title = t.title.as_deref().filter(|s| !s.trim().is_empty());
        let artist = t.artist.as_deref().filter(|s| !s.trim().is_empty());
        match (title, artist) {
            (Some(title), Some(artist)) => Some(format!("{title} \u{2014} {artist}")),
            (Some(title), None) => Some(title.to_string()),
            (None, Some(artist)) => Some(artist.to_string()),
            (None, None) => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::track;

    #[test]
    fn test_track_summary_both_fields() {
        let track = Some(track(|t| {
            t.title = Some("Song".into());
            t.artist = Some("Artist".into());
        }));
        assert_eq!(track_summary(&track), Some("Song \u{2014} Artist".into()));
    }

    #[test]
    fn test_track_summary_title_only() {
        let track = Some(track(|t| {
            t.title = Some("Song".into());
            t.uri = Some("x-sonos-spotify:abc".into());
        }));
        assert_eq!(track_summary(&track), Some("Song".into()));
    }

    #[test]
    fn test_track_summary_uri_only_returns_none() {
        let track = Some(track(|t| t.uri = Some("x-sonos-vli:abc".into())));
        assert_eq!(track_summary(&track), None);
    }

    #[test]
    fn test_track_summary_rincon_uri_returns_none() {
        let track = Some(track(|t| t.uri = Some("x-rincon:RINCON_123".into())));
        assert_eq!(track_summary(&track), None);
    }

    #[test]
    fn test_track_summary_empty() {
        let track = Some(CurrentTrack::new());
        assert_eq!(track_summary(&track), None);
    }

    #[test]
    fn test_track_summary_none() {
        assert_eq!(track_summary(&None), None);
    }
}
