//! What to print: the startup baseline, previous values, and the target filter.
//!
//! Pure bookkeeping over `PropertyChange`s; nothing here touches the network.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use sonos_sdk::{PlaybackState, PropertyChange, RawVariable, SpeakerId};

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

/// Who a raw variable belongs to, from the service whose NOTIFY carried it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagScope {
    /// The speaker's own subscription, e.g. RenderingControl. This includes
    /// ZoneGroupTopology: every speaker reports the household's topology from
    /// its own subscription.
    Speaker(Level),
    /// The group's: AVTransport and Queue (`Level::Coordinator`), or
    /// GroupRenderingControl (`Level::Group`). A group's NOTIFYs are reported
    /// on its coordinator.
    Group(Level),
}

impl DiagScope {
    pub fn of(raw: &RawVariable) -> DiagScope {
        match raw.service.name() {
            "AVTransport" | "Queue" => DiagScope::Group(Level::Coordinator),
            "GroupRenderingControl" => DiagScope::Group(Level::Group),
            _ => DiagScope::Speaker(Level::Speaker),
        }
    }

    /// Whether `filter` lets a variable `speaker` reported through.
    ///
    /// A group's variable is shown for the group the speaker coordinates, and
    /// also as the speaker's own: a member reports its own transport until the
    /// topology says it joined, and diagnostics keep it.
    pub fn passes(
        self,
        filter: &Filter,
        speaker: &SpeakerId,
        coordinator_of: impl Fn(&SpeakerId) -> Option<SpeakerId>,
    ) -> bool {
        match self {
            DiagScope::Speaker(level) => filter.matches(speaker, level, coordinator_of),
            DiagScope::Group(level) => {
                filter.matches(speaker, Level::Speaker, &coordinator_of)
                    || filter.matches(speaker, level, &coordinator_of)
            }
        }
    }
}

/// A raw variable's name, e.g. `RenderingControl/Volume[LF]`: the service, the
/// variable and its channel, if any.
pub fn diag_name(raw: &RawVariable) -> String {
    match &raw.channel {
        Some(channel) => format!("{}/{}[{channel}]", raw.service.name(), raw.variable),
        None => format!("{}/{}", raw.service.name(), raw.variable),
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
    /// Raw variables each speaker has reported, by [`diag_name`].
    diag_seen: HashSet<(SpeakerId, String)>,
    /// When each speaker last gained a subscription its diagnostics cover.
    diag_armed: HashMap<SpeakerId, Instant>,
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
            diag_seen: HashSet::new(),
            diag_armed: HashMap::new(),
        }
    }

    /// Start a settle window for `speaker`'s raw variables: its diagnostics
    /// just began, or it gained a subscription whose first NOTIFY will report
    /// every variable that service has.
    pub fn arm_diagnostics(&mut self, speaker: SpeakerId, now: Instant) {
        self.diag_armed.insert(speaker, now);
    }

    /// Whether to print a raw variable.
    ///
    /// The SDK reports a variable only when its value differs from the last one
    /// that speaker sent, so every report after the first is a change and
    /// prints. The first report of each variable is its startup value, a silent
    /// baseline like a property's, when it arrives within `settle` of the
    /// speaker's last [`arm_diagnostics`](Self::arm_diagnostics).
    pub fn observe_diagnostic(
        &mut self,
        speaker: &SpeakerId,
        raw: &RawVariable,
        at: Instant,
    ) -> bool {
        self.seen = true;
        let first = self.diag_seen.insert((speaker.clone(), diag_name(raw)));
        if !first || self.initial {
            return true;
        }
        let in_window = self
            .diag_armed
            .get(speaker)
            .is_some_and(|armed| at.saturating_duration_since(*armed) <= self.settle);
        !in_window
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
    use sonos_sdk::{SonosProperty, Volume};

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

    fn rc(variable: &str, value: &str) -> RawVariable {
        RawVariable::new(<Volume as SonosProperty>::SERVICE, variable, value)
    }

    #[test]
    fn a_diagnostics_first_value_in_the_window_is_a_baseline_and_later_ones_print() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::from_secs(3), false, true);
        t.arm_diagnostics(id("A"), start);
        assert!(!t.observe_diagnostic(&id("A"), &rc("SubPolarity", "0"), start));
        assert!(t.observe_diagnostic(&id("A"), &rc("SubPolarity", "1"), start));
        // Another speaker's variable of the same name is its own baseline.
        t.arm_diagnostics(id("B"), start);
        assert!(!t.observe_diagnostic(&id("B"), &rc("SubPolarity", "0"), start));
        // A channel makes it a different variable.
        let lf = rc("Volume", "100").with_channel("LF");
        assert!(!t.observe_diagnostic(&id("A"), &lf, start));
        assert!(t.observe_diagnostic(
            &id("A"),
            &rc("Volume", "100"),
            start + Duration::from_secs(4)
        ));
        assert!(t.seen_any());
    }

    #[test]
    fn a_diagnostic_first_seen_outside_any_window_prints() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::from_secs(3), false, true);
        assert!(t.observe_diagnostic(&id("A"), &rc("SubPolarity", "0"), start));
        t.arm_diagnostics(id("B"), start);
        assert!(t.observe_diagnostic(
            &id("B"),
            &rc("SubPolarity", "0"),
            start + Duration::from_secs(4)
        ));
    }

    #[test]
    fn initial_prints_diagnostic_baselines() {
        let start = Instant::now();
        let mut t = Tracker::new(Duration::from_secs(3), true, true);
        t.arm_diagnostics(id("A"), start);
        assert!(t.observe_diagnostic(&id("A"), &rc("SubPolarity", "0"), start));
    }

    #[test]
    fn diagnostic_scope_follows_the_service() {
        use sonos_sdk::{GroupVolume, RoomName};
        let avt = RawVariable::new(
            <PlaybackState as SonosProperty>::SERVICE,
            "CurrentPlayMode",
            "NORMAL",
        );
        assert_eq!(DiagScope::of(&avt), DiagScope::Group(Level::Coordinator));
        let grc = RawVariable::new(<GroupVolume as SonosProperty>::SERVICE, "GroupVolume", "1");
        assert_eq!(DiagScope::of(&grc), DiagScope::Group(Level::Group));
        let zgt = RawVariable::new(
            <RoomName as SonosProperty>::SERVICE,
            "ZoneGroupState",
            "<x/>",
        );
        assert_eq!(DiagScope::of(&zgt), DiagScope::Speaker(Level::Speaker));
        assert_eq!(
            DiagScope::of(&rc("SubPolarity", "0")),
            DiagScope::Speaker(Level::Speaker)
        );
        assert_eq!(
            diag_name(&rc("Volume", "1").with_channel("LF")),
            "RenderingControl/Volume[LF]"
        );
        assert_eq!(diag_name(&avt), "AVTransport/CurrentPlayMode");
    }

    #[test]
    fn diagnostic_filtering_by_scope() {
        // Kitchen (K) is grouped under Living Room (L); Office (O) is alone.
        let coordinator_of = |s: &SpeakerId| match s.as_str() {
            "K" | "L" => Some(id("L")),
            "O" => Some(id("O")),
            _ => None,
        };
        let own = DiagScope::Speaker(Level::Speaker);
        let transport = DiagScope::Group(Level::Coordinator);
        let kitchen = Filter::Speaker(id("K"));
        assert!(own.passes(&kitchen, &id("K"), coordinator_of));
        assert!(!own.passes(&kitchen, &id("L"), coordinator_of));
        // The group's transport, reported on its coordinator.
        assert!(transport.passes(&kitchen, &id("L"), coordinator_of));
        // Kitchen's own transport report, before the topology says it joined.
        assert!(transport.passes(&kitchen, &id("K"), coordinator_of));
        assert!(!transport.passes(&kitchen, &id("O"), coordinator_of));
        let office = Filter::Group(id("O"));
        assert!(!transport.passes(&office, &id("L"), coordinator_of));
        assert!(own.passes(&office, &id("O"), coordinator_of));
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
