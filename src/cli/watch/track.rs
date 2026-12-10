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
    /// The household's, e.g. the alarm list: every speaker reports the same
    /// value. Watched once, through `SonosSystem`, and reported once, under
    /// no speaker.
    System,
}

/// The id the tracker files household values under, so the same value
/// reported through two speakers prints once. No speaker has an empty id.
pub fn household() -> SpeakerId {
    SpeakerId::new("")
}

impl Level {
    pub fn of_key(key: WatchKey) -> Level {
        use WatchKey::*;
        match key {
            PlaybackState | Position | CurrentTrack | NextTrack | MediaSource | QueuePosition
            | Queue | PlayMode | ValidPlayModes | CrossfadeMode | SleepTimer | TransportActions
            | TransportStatus | AlarmRunning | SnoozeRunning => Level::Coordinator,
            GroupName | GroupVolume | GroupMute | GroupVolumeChangeable => Level::Group,
            Alarms | Favorites | Playlists | SoftwareUpdate => Level::System,
            Volume | Mute | Bass | Treble | Loudness | Balance | OutputFixed | Trueplay
            | TrueplayAvailable | SubEnabled | SubLevel | SurroundEnabled | SurroundLevel
            | MusicSurroundLevel | SurroundMode | NightMode | SpeechEnhancement
            | SpeechEnhanceEnabled | AudioDelay | HeightChannelLevel | OpticalConnected
            | IrRepeater | LedFeedback | LineInConnected | LineInLevel | StatusLight
            | ButtonLock | MicEnabled | Battery | RoomName | SoftwareVersion | BondedSet
            | GroupMembership => Level::Speaker,
        }
    }

    pub fn of_change(change: &PropertyChange) -> Level {
        match change {
            PropertyChange::PlaybackState(_)
            | PropertyChange::Position(_)
            | PropertyChange::CurrentTrack(_)
            | PropertyChange::NextTrack(_)
            | PropertyChange::MediaSource(_)
            | PropertyChange::QueuePosition(_)
            | PropertyChange::Queue(_)
            | PropertyChange::PlayMode(_)
            | PropertyChange::ValidPlayModes(_)
            | PropertyChange::CrossfadeMode(_)
            | PropertyChange::SleepTimer(_)
            | PropertyChange::TransportActions(_)
            | PropertyChange::TransportStatus(_)
            | PropertyChange::AlarmRunning(_)
            | PropertyChange::SnoozeRunning(_) => Level::Coordinator,
            PropertyChange::GroupName(_)
            | PropertyChange::GroupVolume(_)
            | PropertyChange::GroupMute(_)
            | PropertyChange::GroupVolumeChangeable(_) => Level::Group,
            PropertyChange::Alarms(_)
            | PropertyChange::Favorites(_)
            | PropertyChange::Playlists(_)
            | PropertyChange::SoftwareUpdate(_) => Level::System,
            _ => Level::Speaker,
        }
    }
}

/// Who a raw variable belongs to, from the service whose NOTIFY carried it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagScope {
    /// The speaker's own subscription, e.g. RenderingControl. This includes
    /// ZoneGroupTopology: every speaker reports the household's topology from
    /// its own subscription. AlarmClock and ContentDirectory are
    /// `Level::System`: one speaker reports them for the household, so every
    /// filter keeps them.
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
            // Read through one speaker for the whole household, like the
            // alarms, favorites and playlists they carry.
            "AlarmClock" | "ContentDirectory" => DiagScope::Speaker(Level::System),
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
        }
    }

    /// Whether to print a raw variable.
    ///
    /// The SDK reports a variable only when its value differs from the last one
    /// that speaker sent, so every report after the first is a change and
    /// prints. The first report of each variable is a silent baseline whenever
    /// it arrives, unless `initial`: a subscription's first NOTIFY carries
    /// every variable of its service, and a speaker that started out polling
    /// sends it long after any settle window, when printing it would flood
    /// the output with dozens of values that did not change.
    pub fn observe_diagnostic(&mut self, speaker: &SpeakerId, raw: &RawVariable) -> bool {
        self.seen = true;
        let first = self.diag_seen.insert((speaker.clone(), diag_name(raw)));
        !first || self.initial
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
    /// group it is in right now, and the household's.
    Speaker(SpeakerId),
    /// Everything in the group this speaker coordinates: its playback and
    /// group properties, its members' own properties, and the household's.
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
        match (self, level) {
            // Every speaker shares the household's values, the target too.
            (Filter::All, _) | (_, Level::System) => true,
            (Filter::Speaker(target), Level::Speaker) => speaker == target,
            (Filter::Speaker(target), Level::Coordinator | Level::Group) => {
                coordinator_of(target).as_ref() == Some(speaker)
            }
            (Filter::Group(coordinator), _) => {
                coordinator_of(speaker).as_ref() == Some(coordinator)
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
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
    fn a_diagnostics_first_value_is_a_baseline_and_later_ones_print() {
        let mut t = Tracker::new(Duration::from_secs(3), false, true);
        assert!(!t.observe_diagnostic(&id("A"), &rc("SubPolarity", "0")));
        assert!(t.observe_diagnostic(&id("A"), &rc("SubPolarity", "1")));
        // Another speaker's variable of the same name is its own baseline.
        assert!(!t.observe_diagnostic(&id("B"), &rc("SubPolarity", "0")));
        // A channel makes it a different variable.
        let lf = rc("Volume", "100").with_channel("LF");
        assert!(!t.observe_diagnostic(&id("A"), &lf));
        assert!(!t.observe_diagnostic(&id("A"), &rc("Volume", "100")));
        assert!(t.observe_diagnostic(&id("A"), &rc("Volume", "90")));
        assert!(t.seen_any());
    }

    /// A speaker that started out polling sends its first NOTIFY, with every
    /// variable of the service, long after startup. Those are first reports,
    /// not changes: printing them flooded the output with about 80 lines.
    #[test]
    fn a_diagnostics_first_value_is_a_baseline_however_late_it_arrives() {
        let mut t = Tracker::new(Duration::from_secs(3), false, true);
        for variable in ["SubPolarity", "Bass", "Treble", "Loudness"] {
            assert!(
                !t.observe_diagnostic(&id("A"), &rc(variable, "0")),
                "{variable}"
            );
        }
        assert!(t.observe_diagnostic(&id("A"), &rc("Bass", "2")));
    }

    #[test]
    fn initial_prints_diagnostic_baselines() {
        let mut t = Tracker::new(Duration::from_secs(3), true, true);
        assert!(t.observe_diagnostic(&id("A"), &rc("SubPolarity", "0")));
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
        // The household's, read through Living Room, pass every filter.
        let alarms = RawVariable::new(
            <sonos_sdk::Alarms as SonosProperty>::SERVICE,
            "AlarmListVersion",
            "RINCON_L:12",
        );
        let favorites = RawVariable::new(
            <sonos_sdk::Favorites as SonosProperty>::SERVICE,
            "FavoritesUpdateID",
            "4",
        );
        for raw in [alarms, favorites] {
            assert_eq!(DiagScope::of(&raw), DiagScope::Speaker(Level::System));
            for f in [&kitchen, &office, &Filter::Group(id("L"))] {
                assert!(
                    DiagScope::of(&raw).passes(f, &id("L"), coordinator_of),
                    "{f:?}"
                );
            }
        }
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

    /// Every key's level, as `Level::of_key` gives it, matches the level of
    /// the change the SDK sends for it, so a key is watched where its changes
    /// are printed from.
    #[test]
    fn every_keys_level_matches_its_changes_level() {
        use clap::ValueEnum;
        let changes = sample_changes();
        // `Position` and `GroupMembership` are not exported, so no sample
        // can be built here; `levels_agree_for_keys_and_changes` covers them.
        let skipped = [WatchKey::Position, WatchKey::GroupMembership];
        for key in WatchKey::value_variants() {
            if skipped.contains(key) {
                continue;
            }
            let change = changes
                .iter()
                .find(|c| c.key() == key.key())
                .unwrap_or_else(|| panic!("no sample change for {key:?}"));
            assert_eq!(Level::of_key(*key), Level::of_change(change), "{key:?}");
        }
    }

    #[test]
    fn household_values_pass_every_filter() {
        let coordinator_of = |s: &SpeakerId| match s.as_str() {
            "K" | "L" => Some(id("L")),
            _ => None,
        };
        for f in [
            Filter::All,
            Filter::Speaker(id("K")),
            Filter::Group(id("L")),
            Filter::Speaker(id("O")),
        ] {
            assert!(
                f.matches(&household(), Level::System, coordinator_of),
                "{f:?}"
            );
        }
    }

    /// One change per `WatchKey` but `position` and `group_membership`,
    /// whose types are not exported, for tests that cover every key.
    pub(crate) fn sample_changes() -> Vec<PropertyChange> {
        use sonos_sdk::*;
        vec![
            PropertyChange::Volume(Volume::new(20)),
            PropertyChange::Mute(Mute::new(true)),
            PropertyChange::Bass(Bass::new(1)),
            PropertyChange::Treble(Treble::new(-1)),
            PropertyChange::Loudness(Loudness::new(true)),
            PropertyChange::Balance(Balance::new(100, 80)),
            PropertyChange::OutputFixed(OutputFixed::new(false)),
            PropertyChange::Trueplay(Trueplay::new(true)),
            PropertyChange::TrueplayAvailable(TrueplayAvailable::new(true)),
            PropertyChange::SubEnabled(SubEnabled::new(true)),
            PropertyChange::SubLevel(SubLevel::new(2)),
            PropertyChange::SurroundEnabled(SurroundEnabled::new(true)),
            PropertyChange::SurroundLevel(SurroundLevel::new(0)),
            PropertyChange::MusicSurroundLevel(MusicSurroundLevel::new(1)),
            PropertyChange::SurroundMode(SurroundMode::Full),
            PropertyChange::NightMode(NightMode::new(false)),
            PropertyChange::SpeechEnhancement(SpeechEnhancement::new(3)),
            PropertyChange::SpeechEnhanceEnabled(SpeechEnhanceEnabled::new(true)),
            PropertyChange::AudioDelay(AudioDelay::new(2)),
            PropertyChange::HeightChannelLevel(HeightChannelLevel::new(-2)),
            PropertyChange::OpticalConnected(OpticalConnected::new(true)),
            PropertyChange::IrRepeater(IrRepeater::On),
            PropertyChange::LedFeedback(LedFeedback::new(true)),
            PropertyChange::LineInConnected(LineInConnected::new(false)),
            PropertyChange::LineInLevel(LineInLevel::new(4, 4)),
            PropertyChange::StatusLight(StatusLight::new(true)),
            PropertyChange::ButtonLock(ButtonLock::new(false)),
            PropertyChange::MicEnabled(MicEnabled::new(true)),
            PropertyChange::Battery(Battery::new(85, ChargingState::Charging, Some(35))),
            PropertyChange::RoomName(RoomName::new("Kitchen")),
            PropertyChange::SoftwareVersion(SoftwareVersion::new("85.0-64200")),
            PropertyChange::BondedSet(BondedSet::standalone()),
            PropertyChange::PlaybackState(PlaybackState::Playing),
            PropertyChange::CurrentTrack(CurrentTrack::new().with_title("Reckoner")),
            PropertyChange::NextTrack(NextTrack::new().with_title("House of Cards")),
            PropertyChange::MediaSource(MediaSource::new("x-rincon-queue:RINCON_A#0")),
            PropertyChange::QueuePosition(QueuePosition::new(3, 12)),
            PropertyChange::Queue(Queue::new(vec![QueueItem::new(1)], 4)),
            PropertyChange::PlayMode(PlayMode::Normal),
            PropertyChange::ValidPlayModes(ValidPlayModes::from_upnp("SHUFFLE,REPEAT")),
            PropertyChange::CrossfadeMode(CrossfadeMode::new(false)),
            PropertyChange::SleepTimer(SleepTimer::off()),
            PropertyChange::TransportActions(TransportActions::from_upnp("Play, Stop")),
            PropertyChange::TransportStatus(TransportStatus::Ok),
            PropertyChange::AlarmRunning(AlarmRunning::new(false)),
            PropertyChange::SnoozeRunning(SnoozeRunning::new(false)),
            PropertyChange::GroupName(GroupName::new("Living Room + 1")),
            PropertyChange::GroupVolume(GroupVolume::new(30)),
            PropertyChange::GroupMute(GroupMute::new(false)),
            PropertyChange::GroupVolumeChangeable(GroupVolumeChangeable::new(true)),
            PropertyChange::Alarms(Alarms::new(vec![])),
            PropertyChange::Favorites(Favorites::new(vec![])),
            PropertyChange::Playlists(Playlists::new(vec![])),
            PropertyChange::SoftwareUpdate(SoftwareUpdate::none()),
        ]
    }
}
