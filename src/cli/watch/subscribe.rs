//! Holding a watch on every property `sonos watch` reports.
//!
//! The SDK has no "watch everything" call, and only watched properties emit
//! changes, so this keeps one `WatchHandle` per (speaker, property). Speaker
//! properties are watched on every speaker. Playback and group properties are
//! watched on coordinators only: a member watching them would report each
//! change a second time.

use std::collections::{HashMap, HashSet};

use sonos_sdk::{Group, SdkError, SonosSystem, Speaker, SpeakerId, WatchHandle, WatchMode};

use super::track::Level;
use crate::cli::WatchKey;

/// A watch handle with its property type erased.
trait Held {
    fn mode(&self) -> WatchMode;
}

impl<P> Held for WatchHandle<P> {
    fn mode(&self) -> WatchMode {
        WatchHandle::mode(self)
    }
}

type Acquired = Result<Box<dyn Held>, SdkError>;

#[derive(Default)]
pub struct WatchSet {
    held: HashMap<(SpeakerId, WatchKey), Box<dyn Held>>,
}

impl WatchSet {
    /// Hold exactly the watches the current topology calls for, and return the
    /// ones that are new.
    ///
    /// New handles are acquired before old ones drop, so a subscription both
    /// sets share stays open. A watch that fails is left out and retried on the
    /// next sync.
    pub fn sync(
        &mut self,
        system: &SonosSystem,
        keys: &HashSet<WatchKey>,
    ) -> Vec<(SpeakerId, WatchKey)> {
        let groups = system.groups();
        let members: HashSet<SpeakerId> = groups
            .iter()
            .flat_map(|g| {
                let coordinator = g.coordinator_id();
                g.member_ids()
                    .into_iter()
                    .filter(move |id| *id != coordinator)
            })
            .collect();

        let mut old = std::mem::take(&mut self.held);
        let mut armed = Vec::new();
        let mut keep = |id: &SpeakerId, key: WatchKey, acquire: &dyn Fn() -> Option<Acquired>| {
            let pair = (id.clone(), key);
            if let Some(handle) = old.remove(&pair) {
                self.held.insert(pair, handle);
                return;
            }
            match acquire() {
                Some(Ok(handle)) => {
                    self.held.insert(pair.clone(), handle);
                    armed.push(pair);
                }
                Some(Err(e)) => tracing::warn!("watch: cannot watch {} on {}: {e}", key.key(), id),
                None => {}
            }
        };

        for speaker in system.speakers() {
            let coordinates = !members.contains(&speaker.id);
            for &key in keys {
                let wanted = match Level::of_key(key) {
                    Level::Speaker => true,
                    Level::Coordinator => coordinates,
                    Level::Group => false,
                };
                if wanted {
                    keep(&speaker.id, key, &|| watch_speaker(&speaker, key));
                }
            }
        }
        for group in &groups {
            for &key in keys {
                if Level::of_key(key) == Level::Group {
                    keep(&group.coordinator_id(), key, &|| watch_group(group, key));
                }
            }
        }
        armed
    }

    /// Whether any watch has fallen back to polling, which means UPnP events
    /// are not reaching this machine.
    pub fn polling(&self) -> bool {
        self.held.values().any(|h| h.mode() == WatchMode::Polling)
    }

    #[cfg(test)]
    pub fn holds(&self, id: &SpeakerId, key: WatchKey) -> bool {
        self.held.contains_key(&(id.clone(), key))
    }
}

fn boxed<P: 'static>(r: Result<WatchHandle<P>, SdkError>) -> Option<Acquired> {
    Some(r.map(|h| Box::new(h) as Box<dyn Held>))
}

fn watch_speaker(s: &Speaker, key: WatchKey) -> Option<Acquired> {
    use WatchKey::*;
    match key {
        Volume => boxed(s.volume.watch()),
        Mute => boxed(s.mute.watch()),
        Bass => boxed(s.bass.watch()),
        Treble => boxed(s.treble.watch()),
        Loudness => boxed(s.loudness.watch()),
        SubEnabled => boxed(s.sub_enabled.watch()),
        SubLevel => boxed(s.sub_level.watch()),
        SurroundEnabled => boxed(s.surround_enabled.watch()),
        SurroundLevel => boxed(s.surround_level.watch()),
        MusicSurroundLevel => boxed(s.music_surround_level.watch()),
        SurroundMode => boxed(s.surround_mode.watch()),
        NightMode => boxed(s.night_mode.watch()),
        SpeechEnhancement => boxed(s.speech_enhancement.watch()),
        AudioDelay => boxed(s.audio_delay.watch()),
        PlaybackState => boxed(s.playback_state.watch()),
        Position => boxed(s.position.watch()),
        CurrentTrack => boxed(s.current_track.watch()),
        PlayMode => boxed(s.play_mode.watch()),
        CrossfadeMode => boxed(s.crossfade_mode.watch()),
        SleepTimer => boxed(s.sleep_timer.watch()),
        GroupMembership => boxed(s.group_membership.watch()),
        GroupVolume | GroupMute | GroupVolumeChangeable => None,
    }
}

fn watch_group(g: &Group, key: WatchKey) -> Option<Acquired> {
    match key {
        WatchKey::GroupVolume => boxed(g.volume.watch()),
        WatchKey::GroupMute => boxed(g.mute.watch()),
        WatchKey::GroupVolumeChangeable => boxed(g.volume_changeable.watch()),
        _ => None,
    }
}
