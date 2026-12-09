//! What to print: the startup baseline, previous values, and the target filter.
//!
//! Pure bookkeeping over `PropertyChange`s; nothing here touches the network.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use sonos_sdk::{PlaybackState, PropertyChange, SpeakerId};

use crate::cli::WatchKey;

/// Where a property lives, which decides who reports it and how it is labelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Each speaker's own, e.g. volume.
    Speaker,
    /// Owned by the group's coordinator and shared by its members, e.g. the
    /// track. Reported once, under the coordinator.
    Coordinator,
    /// A group property, e.g. group volume. Reported under the coordinator.
    Group,
}

impl Level {
    pub fn of_key(key: WatchKey) -> Level {
        use WatchKey::*;
        match key {
            PlaybackState | Position | CurrentTrack | PlayMode | CrossfadeMode | SleepTimer => {
                Level::Coordinator
            }
            GroupVolume | GroupMute | GroupVolumeChangeable => Level::Group,
            _ => Level::Speaker,
        }
    }

    pub fn of_change(change: &PropertyChange) -> Level {
        match change {
            PropertyChange::PlaybackState(_)
            | PropertyChange::Position(_)
            | PropertyChange::CurrentTrack(_)
            | PropertyChange::PlayMode(_)
            | PropertyChange::CrossfadeMode(_)
            | PropertyChange::SleepTimer(_) => Level::Coordinator,
            PropertyChange::GroupVolume(_)
            | PropertyChange::GroupMute(_)
            | PropertyChange::GroupVolumeChangeable(_) => Level::Group,
            _ => Level::Speaker,
        }
    }
}

/// What to do with one observed change.
#[derive(Debug)]
pub enum Verdict {
    /// The startup value: record it, print nothing.
    Baseline,
    /// Print it, with the value it replaced when that is known.
    Print(Option<PropertyChange>),
    /// Neither print nor record it.
    Skip,
}

/// Remembers the last value of each (speaker, property) so a line can show
/// `previous → new`, and holds back the burst of startup values.
///
/// A new subscription's first NOTIFY carries every current value. Each pair is
/// *armed* when its watch is acquired, and the first value seen within `settle`
/// of that is a silent baseline. A first value arriving later is a real change
/// and prints, with no previous value. Keys a speaker never reports never get a
/// baseline, so nothing real is swallowed.
pub struct Tracker {
    last: HashMap<(SpeakerId, &'static str), PropertyChange>,
    armed: HashMap<(SpeakerId, &'static str), Instant>,
    settle: Duration,
    initial: bool,
    hide_transitioning: bool,
    seen: bool,
}

impl Tracker {
    /// `initial` prints baselines too. `hide_transitioning` drops the
    /// momentary `transitioning` state, which is noise to a person reading but
    /// a real state to a program.
    pub fn new(settle: Duration, initial: bool, hide_transitioning: bool) -> Self {
        Self {
            last: HashMap::new(),
            armed: HashMap::new(),
            settle,
            initial,
            hide_transitioning,
            seen: false,
        }
    }

    pub fn arm(&mut self, speaker: SpeakerId, key: &'static str, now: Instant) {
        self.armed.insert((speaker, key), now);
    }

    /// Whether any speaker has reported anything yet.
    pub fn seen_any(&self) -> bool {
        self.seen
    }

    pub fn observe(
        &mut self,
        speaker: &SpeakerId,
        change: &PropertyChange,
        at: Instant,
    ) -> Verdict {
        self.seen = true;
        if self.hide_transitioning
            && matches!(
                change,
                PropertyChange::PlaybackState(PlaybackState::Transitioning)
            )
        {
            return Verdict::Skip;
        }
        let pair = (speaker.clone(), change.key());
        // A regroup gives the group a new id, and the SDK reports every group
        // value again under it even when nothing changed.
        if self
            .last
            .get(&pair)
            .is_some_and(|last| same_value(last, change))
        {
            return Verdict::Skip;
        }
        let previous = self.last.insert(pair.clone(), change.clone());
        if previous.is_some() || self.initial {
            return Verdict::Print(previous);
        }
        let in_window = self
            .armed
            .get(&pair)
            .is_some_and(|armed| at.saturating_duration_since(*armed) <= self.settle);
        if in_window {
            Verdict::Baseline
        } else {
            Verdict::Print(None)
        }
    }
}

/// Whether two changes carry the same value. `PropertyChange` has no
/// `PartialEq`, but every value it carries does, and `Debug` shows all of it.
fn same_value(a: &PropertyChange, b: &PropertyChange) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

/// Which events the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filter {
    All,
    /// A speaker's own properties, plus playback and group properties of the
    /// group it is in right now.
    Speaker(SpeakerId),
    /// Everything in the group this speaker coordinates: its playback and
    /// group properties, and its members' own properties.
    Group(SpeakerId),
}

impl Filter {
    /// `coordinator_of` reads the current topology, so the filter follows a
    /// speaker that regroups.
    pub fn matches(
        &self,
        speaker: &SpeakerId,
        level: Level,
        coordinator_of: impl Fn(&SpeakerId) -> Option<SpeakerId>,
    ) -> bool {
        match self {
            Filter::All => true,
            Filter::Speaker(target) => match level {
                Level::Speaker => speaker == target,
                Level::Coordinator | Level::Group => {
                    coordinator_of(target).as_ref() == Some(speaker)
                }
            },
            Filter::Group(coordinator) => coordinator_of(speaker).as_ref() == Some(coordinator),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sonos_sdk::Volume;

    fn id(s: &str) -> SpeakerId {
        SpeakerId::new(s)
    }

    fn volume(v: u8) -> PropertyChange {
        PropertyChange::Volume(Volume::new(v))
    }

    fn printed(verdict: Verdict) -> Option<Option<PropertyChange>> {
        match verdict {
            Verdict::Print(previous) => Some(previous),
            _ => None,
        }
    }

    #[test]
    fn a_repeated_value_is_not_a_change() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::ZERO, false, true);
        t.observe(&id("A"), &volume(20), start);
        assert!(matches!(
            t.observe(&id("A"), &volume(20), start),
            Verdict::Skip
        ));
        assert_eq!(
            printed(t.observe(&id("A"), &volume(21), start))
                .flatten()
                .map(|p| format!("{p:?}")),
            Some(format!("{:?}", volume(20))),
            "the repeat must not replace the previous value"
        );
    }

    #[test]
    fn first_value_inside_the_settle_window_is_a_silent_baseline() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::from_secs(3), false, true);
        t.arm(id("A"), "volume", start);
        assert!(matches!(
            t.observe(&id("A"), &volume(20), start + Duration::from_secs(1)),
            Verdict::Baseline
        ));
    }

    #[test]
    fn second_value_prints_with_the_one_it_replaced() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::from_secs(3), false, true);
        t.arm(id("A"), "volume", start);
        t.observe(&id("A"), &volume(20), start);
        let previous = printed(t.observe(&id("A"), &volume(25), start))
            .expect("prints")
            .expect("has a previous value");
        assert!(matches!(previous, PropertyChange::Volume(v) if v.0 == 20));
    }

    #[test]
    fn first_value_after_the_window_prints_with_no_previous() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::from_secs(3), false, true);
        t.arm(id("A"), "volume", start);
        let verdict = t.observe(&id("A"), &volume(20), start + Duration::from_secs(4));
        assert!(matches!(printed(verdict), Some(None)));
    }

    #[test]
    fn initial_prints_the_baseline() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::from_secs(3), true, true);
        t.arm(id("A"), "volume", start);
        assert!(matches!(
            printed(t.observe(&id("A"), &volume(20), start)),
            Some(None)
        ));
    }

    #[test]
    fn transitioning_is_skipped_and_not_remembered_when_hidden() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::ZERO, false, true);
        let playing = PropertyChange::PlaybackState(PlaybackState::Playing);
        let moving = PropertyChange::PlaybackState(PlaybackState::Transitioning);
        t.observe(&id("A"), &playing, start);
        assert!(matches!(t.observe(&id("A"), &moving, start), Verdict::Skip));
        // A track change: `playing` again is no change once `transitioning` is
        // hidden, so only the new track prints.
        assert!(matches!(
            t.observe(&id("A"), &playing, start),
            Verdict::Skip
        ));
        let paused = PropertyChange::PlaybackState(PlaybackState::Paused);
        assert!(matches!(
            printed(t.observe(&id("A"), &paused, start)),
            Some(Some(PropertyChange::PlaybackState(PlaybackState::Playing)))
        ));
    }

    #[test]
    fn transitioning_prints_when_not_hidden() {
        let mut t = Tracker::new(Duration::ZERO, false, false);
        let moving = PropertyChange::PlaybackState(PlaybackState::Transitioning);
        assert!(printed(t.observe(&id("A"), &moving, Instant::now())).is_some());
    }

    #[test]
    fn speaker_filter_follows_the_speakers_current_group() {
        // Kitchen (K) is grouped under Living Room (L); Office (O) is alone.
        let coordinator_of = |s: &SpeakerId| match s.as_str() {
            "K" | "L" => Some(id("L")),
            "O" => Some(id("O")),
            _ => None,
        };
        let f = Filter::Speaker(id("K"));
        assert!(f.matches(&id("K"), Level::Speaker, coordinator_of));
        assert!(f.matches(&id("L"), Level::Coordinator, coordinator_of));
        assert!(f.matches(&id("L"), Level::Group, coordinator_of));
        assert!(!f.matches(&id("L"), Level::Speaker, coordinator_of));
        assert!(!f.matches(&id("O"), Level::Speaker, coordinator_of));
        assert!(!f.matches(&id("O"), Level::Coordinator, coordinator_of));
    }

    #[test]
    fn group_filter_covers_members_and_excludes_other_groups() {
        let coordinator_of = |s: &SpeakerId| match s.as_str() {
            "K" | "L" => Some(id("L")),
            "O" => Some(id("O")),
            _ => None,
        };
        let f = Filter::Group(id("L"));
        assert!(f.matches(&id("K"), Level::Speaker, coordinator_of));
        assert!(f.matches(&id("L"), Level::Coordinator, coordinator_of));
        assert!(!f.matches(&id("O"), Level::Speaker, coordinator_of));
    }

    #[test]
    fn levels_agree_for_keys_and_changes() {
        assert_eq!(Level::of_key(WatchKey::Volume), Level::Speaker);
        assert_eq!(Level::of_change(&volume(1)), Level::Speaker);
        assert_eq!(Level::of_key(WatchKey::PlaybackState), Level::Coordinator);
        assert_eq!(
            Level::of_change(&PropertyChange::PlaybackState(PlaybackState::Paused)),
            Level::Coordinator
        );
        assert_eq!(Level::of_key(WatchKey::GroupVolume), Level::Group);
        assert_eq!(Level::of_key(WatchKey::GroupMembership), Level::Speaker);
    }
}
