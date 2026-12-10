//! Holding a watch on every property `sonos watch` reports.
//!
//! The SDK has no "watch everything" call, and only watched properties emit
//! changes, so this keeps one `WatchHandle` per (speaker, property). Speaker
//! properties are watched on every speaker. Playback and group properties are
//! watched on coordinators only: a member watching them would report each
//! change a second time. Household properties are watched once, through the
//! `SonosSystem` handles. A speaker without the hardware a property needs
//! (a line-in, an HTControl soundbar) has no handle for it and is skipped.

use std::collections::{HashMap, HashSet};

use sonos_sdk::{Group, SdkError, SonosSystem, Speaker, SpeakerId, WatchHandle, WatchMode};

use super::track::{household, Level};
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
                    Level::Group | Level::System => false,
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
        for &key in keys {
            if Level::of_key(key) == Level::System {
                keep(&household(), key, &|| watch_household(system, key));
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
        Balance => boxed(s.balance.watch()),
        OutputFixed => boxed(s.output_fixed.watch()),
        Trueplay => boxed(s.trueplay.watch()),
        TrueplayAvailable => boxed(s.trueplay_available.watch()),
        SubEnabled => boxed(s.sub_enabled.watch()),
        SubLevel => boxed(s.sub_level.watch()),
        SurroundEnabled => boxed(s.surround_enabled.watch()),
        SurroundLevel => boxed(s.surround_level.watch()),
        MusicSurroundLevel => boxed(s.music_surround_level.watch()),
        SurroundMode => boxed(s.surround_mode.watch()),
        NightMode => boxed(s.night_mode.watch()),
        SpeechEnhancement => boxed(s.speech_enhancement.watch()),
        SpeechEnhanceEnabled => boxed(s.speech_enhance_enabled.watch()),
        AudioDelay => boxed(s.audio_delay.watch()),
        HeightChannelLevel => boxed(s.height_channel_level.watch()),
        // Only some models have these: `None` is skipped without a word.
        OpticalConnected => boxed(s.optical_connected.as_ref()?.watch()),
        IrRepeater => boxed(s.ir_repeater.as_ref()?.watch()),
        LedFeedback => boxed(s.led_feedback.as_ref()?.watch()),
        LineInConnected => boxed(s.line_in_connected.as_ref()?.watch()),
        LineInLevel => boxed(s.line_in_level.as_ref()?.watch()),
        StatusLight => boxed(s.status_light.watch()),
        ButtonLock => boxed(s.button_lock.watch()),
        MicEnabled => boxed(s.mic_enabled.watch()),
        Battery => boxed(s.battery.watch()),
        RoomName => boxed(s.room_name.watch()),
        SoftwareVersion => boxed(s.software_version.watch()),
        BondedSet => boxed(s.bonded_set.watch()),
        PlaybackState => boxed(s.playback_state.watch()),
        Position => boxed(s.position.watch()),
        CurrentTrack => boxed(s.current_track.watch()),
        NextTrack => boxed(s.next_track.watch()),
        MediaSource => boxed(s.media_source.watch()),
        QueuePosition => boxed(s.queue_position.watch()),
        Queue => boxed(s.queue.watch()),
        PlayMode => boxed(s.play_mode.watch()),
        ValidPlayModes => boxed(s.valid_play_modes.watch()),
        CrossfadeMode => boxed(s.crossfade_mode.watch()),
        SleepTimer => boxed(s.sleep_timer.watch()),
        TransportActions => boxed(s.transport_actions.watch()),
        TransportStatus => boxed(s.transport_status.watch()),
        AlarmRunning => boxed(s.alarm_running.watch()),
        SnoozeRunning => boxed(s.snooze_running.watch()),
        GroupMembership => boxed(s.group_membership.watch()),
        GroupName
        | GroupVolume
        | GroupMute
        | GroupVolumeChangeable
        | Alarms
        | Favorites
        | Playlists
        | SoftwareUpdate => None,
    }
}

fn watch_group(g: &Group, key: WatchKey) -> Option<Acquired> {
    match key {
        WatchKey::GroupName => boxed(g.name.watch()),
        WatchKey::GroupVolume => boxed(g.volume.watch()),
        WatchKey::GroupMute => boxed(g.mute.watch()),
        WatchKey::GroupVolumeChangeable => boxed(g.volume_changeable.watch()),
        _ => None,
    }
}

/// The household's properties, through the handles `SonosSystem` hangs them
/// on. Each is `None` only when the system has no speakers.
fn watch_household(system: &SonosSystem, key: WatchKey) -> Option<Acquired> {
    match key {
        WatchKey::Alarms => boxed(system.alarms()?.watch()),
        WatchKey::Favorites => boxed(system.favorites()?.watch()),
        WatchKey::Playlists => boxed(system.playlists()?.watch()),
        WatchKey::SoftwareUpdate => boxed(system.software_update()?.watch()),
        _ => None,
    }
}
