//! End-to-end `watch` behaviour over offline systems: values are written into
//! the SDK's store, and the resulting change events are fed to the watcher.
//!
//! Volumes stay at 50 or below, matching the rule for live-speaker tests.

use super::*;
use sonos_sdk::sonos_discovery::Device;
use sonos_sdk::{CurrentTrack, GroupVolume, PlaybackState, Volume};

const LR: &str = "RINCON_LR";
const KITCHEN: &str = "RINCON_KITCHEN";
const OFFICE: &str = "RINCON_OFFICE";

/// Living Room coordinating Kitchen; Office on its own. Every speaker is a
/// Sonos One.
fn grouped() -> SonosSystem {
    grouped_models(["Sonos One"; 3])
}

/// `grouped()` with the models of Living Room, Kitchen and Office, in that
/// order.
fn grouped_models(models: [&str; 3]) -> SonosSystem {
    let model_of = |id: &str| match id {
        LR => models[0],
        KITCHEN => models[1],
        _ => models[2],
    };
    let device = |id: &str, name: &str, ip: &str| Device {
        id: id.to_string(),
        name: name.to_string(),
        room_name: name.to_string(),
        ip_address: ip.to_string(),
        port: 1400,
        model_name: model_of(id).to_string(),
    };
    let (lr, kitchen, office) = (
        SpeakerId::new(LR),
        SpeakerId::new(KITCHEN),
        SpeakerId::new(OFFICE),
    );
    SonosSystem::from_devices_offline_with_groups(
        vec![
            device(LR, "Living Room", "192.0.2.10"),
            device(KITCHEN, "Kitchen", "192.0.2.11"),
            device(OFFICE, "Office", "192.0.2.12"),
        ],
        vec![
            (GroupId::new("RINCON_LR:1"), lr.clone(), vec![lr, kitchen]),
            (
                GroupId::new("RINCON_OFFICE:1"),
                office.clone(),
                vec![office],
            ),
        ],
    )
    .expect("offline system")
}

fn watcher<'a>(system: &'a SonosSystem, global: &GlobalFlags, args: &WatchArgs) -> Watcher<'a> {
    // A zero settle window: every first value is a change, so tests need not
    // write a baseline before each assertion.
    Watcher::new(
        system,
        &Config::default(),
        global,
        args,
        Duration::ZERO,
        false,
    )
    .expect("watcher starts")
}

/// Feed every pending change to the watcher and return what it printed.
fn drain(watcher: &mut Watcher, changes: &sonos_sdk::ChangeIterator) -> Vec<String> {
    let mut out = Vec::new();
    for event in changes.try_iter() {
        watcher.push(event, &mut out).expect("writes");
    }
    watcher.flush(&mut out).expect("writes");
    String::from_utf8(out)
        .expect("utf-8")
        .lines()
        // Drop the local-time column and collapse padding, so assertions do not
        // depend on the time zone or on column widths.
        .map(|l| l[10..].split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

fn id(s: &str) -> SpeakerId {
    SpeakerId::new(s)
}

#[test]
fn volume_change_prints_previous_and_new() {
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let state = system.state_manager();

    state.set_property(&id(OFFICE), Volume::new(30));
    state.set_property(&id(OFFICE), Volume::new(35));

    let lines = drain(&mut w, &changes);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with("Office") && lines[0].ends_with("volume 30"),
        "{lines:?}"
    );
    assert!(lines[1].ends_with("30 → 35"), "{lines:?}");
}

#[test]
fn startup_values_are_a_silent_baseline() {
    let system = grouped();
    let changes = system.iter();
    let mut w = Watcher::new(
        &system,
        &Config::default(),
        &GlobalFlags::default(),
        &WatchArgs::default(),
        Duration::from_secs(60),
        false,
    )
    .expect("watcher starts");
    let state = system.state_manager();

    state.set_property(&id(OFFICE), Volume::new(30));
    assert!(
        drain(&mut w, &changes).is_empty(),
        "baseline must not print"
    );

    state.set_property(&id(OFFICE), Volume::new(35));
    let lines = drain(&mut w, &changes);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].ends_with("30 → 35"));
}

#[test]
fn a_group_playback_change_prints_once_labelled_with_the_group() {
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());

    // Written through the member: the SDK stores it on the coordinator.
    system
        .state_manager()
        .set_property(&id(KITCHEN), PlaybackState::Playing);

    let lines = drain(&mut w, &changes);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Living Room +1"), "{lines:?}");
    assert!(lines[0].ends_with("playback_state playing"), "{lines:?}");
}

#[test]
fn group_volume_is_reported_under_the_coordinator() {
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());

    let state = system.state_manager();
    state.set_group_property(&GroupId::new("RINCON_LR:1"), GroupVolume::new(30));
    state.set_group_property(&GroupId::new("RINCON_LR:1"), GroupVolume::new(28));

    let lines = drain(&mut w, &changes);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[1].starts_with("Living Room +1"), "{lines:?}");
    assert!(lines[1].ends_with("group_volume 30 → 28"), "{lines:?}");
}

#[test]
fn json_lines_parse_and_name_the_speaker() {
    let system = grouped();
    let changes = system.iter();
    let args = WatchArgs {
        json: true,
        ..Default::default()
    };
    let mut w = watcher(&system, &GlobalFlags::default(), &args);
    system
        .state_manager()
        .set_property(&id(KITCHEN), Volume::new(20));

    let mut out = Vec::new();
    for event in changes.try_iter() {
        w.push(event, &mut out).unwrap();
    }
    w.flush(&mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    let v: serde_json::Value = serde_json::from_str(text.trim()).expect("one JSON line");
    assert_eq!(v["type"], "volume");
    assert_eq!(v["speaker"]["name"], "Kitchen");
    assert_eq!(v["value"], 20);
    assert!(v.get("group").is_none());
}

#[test]
fn property_selection_hides_the_rest() {
    let system = grouped();
    let changes = system.iter();
    let args = WatchArgs {
        properties: vec![WatchKey::PlaybackState],
        ..Default::default()
    };
    let mut w = watcher(&system, &GlobalFlags::default(), &args);
    let state = system.state_manager();
    state.set_property(&id(OFFICE), Volume::new(30));
    state.set_property(&id(OFFICE), PlaybackState::Paused);

    let lines = drain(&mut w, &changes);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("playback_state"));
}

#[test]
fn speaker_filter_includes_its_groups_playback_but_not_other_speakers() {
    let system = grouped();
    let changes = system.iter();
    let global = GlobalFlags {
        speaker: Some("Kitchen".into()),
        ..Default::default()
    };
    let mut w = watcher(&system, &global, &WatchArgs::default());
    let state = system.state_manager();
    state.set_property(&id(LR), PlaybackState::Playing);
    state.set_property(&id(LR), Volume::new(25));
    state.set_property(&id(OFFICE), Volume::new(10));
    state.set_property(&id(KITCHEN), Volume::new(15));

    let lines = drain(&mut w, &changes);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("playback_state"), "{lines:?}");
    assert!(lines[1].starts_with("Kitchen"), "{lines:?}");
}

#[test]
fn group_filter_covers_its_members() {
    let system = grouped();
    let changes = system.iter();
    let global = GlobalFlags {
        group: Some("Living Room".into()),
        ..Default::default()
    };
    let mut w = watcher(&system, &global, &WatchArgs::default());
    let state = system.state_manager();
    state.set_property(&id(KITCHEN), Volume::new(15));
    state.set_property(&id(OFFICE), Volume::new(10));

    let lines = drain(&mut w, &changes);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Kitchen"), "{lines:?}");
}

#[test]
fn playback_is_watched_on_coordinators_only() {
    let system = grouped();
    let w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    assert!(w.watches.holds(&id(LR), WatchKey::PlaybackState));
    assert!(w.watches.holds(&id(OFFICE), WatchKey::PlaybackState));
    assert!(!w.watches.holds(&id(KITCHEN), WatchKey::PlaybackState));
    assert!(w.watches.holds(&id(KITCHEN), WatchKey::Volume));
    assert!(w.watches.holds(&id(LR), WatchKey::GroupVolume));
    assert!(!w.watches.holds(&id(KITCHEN), WatchKey::GroupVolume));
}

#[test]
fn membership_is_always_watched_even_when_not_shown() {
    let system = grouped();
    let args = WatchArgs {
        properties: vec![WatchKey::Volume],
        ..Default::default()
    };
    let w = watcher(&system, &GlobalFlags::default(), &args);
    assert!(w.watches.holds(&id(KITCHEN), WatchKey::GroupMembership));
    assert!(!w.watches.holds(&id(KITCHEN), WatchKey::Mute));
}

#[test]
fn offline_and_quiet_are_usage_errors() {
    let system = grouped();
    for global in [
        GlobalFlags {
            offline: true,
            ..Default::default()
        },
        GlobalFlags {
            quiet: true,
            ..Default::default()
        },
    ] {
        let err = Watcher::new(
            &system,
            &Config::default(),
            &global,
            &WatchArgs::default(),
            Duration::ZERO,
            false,
        )
        .err()
        .expect("rejected");
        assert!(matches!(err, CliError::Validation(_)), "{err:?}");
    }
}

#[test]
fn unknown_speaker_is_not_found() {
    let system = grouped();
    let global = GlobalFlags {
        speaker: Some("Garage".into()),
        ..Default::default()
    };
    let err = Watcher::new(
        &system,
        &Config::default(),
        &global,
        &WatchArgs::default(),
        Duration::ZERO,
        false,
    )
    .err()
    .expect("rejected");
    assert!(matches!(err, CliError::SpeakerNotFound(_)), "{err:?}");
}

#[test]
fn a_closed_pipe_ends_the_run_successfully() {
    let closed = io::Error::from(io::ErrorKind::BrokenPipe);
    assert_eq!(
        format!("{:?}", write_failed(&closed)),
        format!("{:?}", ExitCode::SUCCESS)
    );
    let other = io::Error::other("disk full");
    assert_ne!(
        format!("{:?}", write_failed(&other)),
        format!("{:?}", ExitCode::SUCCESS)
    );
}

#[test]
fn require_live_fails_when_nothing_reports() {
    let system = grouped();
    let global = GlobalFlags {
        require_live: true,
        ..Default::default()
    };
    let mut w = watcher(&system, &global, &WatchArgs::default());
    let code = w.idle(Instant::now() + Duration::from_secs(1));
    assert_eq!(
        format!("{code:?}"),
        format!("{:?}", Some(ExitCode::from(1)))
    );
}

/// The `-p` names are the SDK keys, so the flag, the text column and the JSON
/// `type` all say the same thing.
#[test]
fn watch_key_names_are_the_sdk_keys() {
    use clap::ValueEnum;
    use sonos_sdk::{Property, PropertyHandle};

    for key in WatchKey::value_variants() {
        assert_eq!(key.to_possible_value().unwrap().get_name(), key.key());
    }
    // The two keys whose types the SDK does not re-export.
    fn key_of<P: Property + sonos_sdk::SonosProperty>(_: &PropertyHandle<P>) -> &'static str {
        P::KEY
    }
    let speaker = grouped().speakers().into_iter().next().unwrap();
    assert_eq!(WatchKey::Position.key(), key_of(&speaker.position));
    assert_eq!(
        WatchKey::GroupMembership.key(),
        key_of(&speaker.group_membership)
    );
}

/// Right after a regroup, a speaker that just became a member can still hold
/// the playback watch it had as a coordinator, so the group's change reaches
/// it too. The line must still print once, from the coordinator.
#[test]
fn a_member_still_watching_playback_does_not_duplicate_the_line() {
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let kitchen = system.speaker("Kitchen").expect("kitchen");
    let _stale = kitchen.playback_state.watch().expect("watch");

    system
        .state_manager()
        .set_property(&id(KITCHEN), PlaybackState::Playing);

    let lines = drain(&mut w, &changes);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("Living Room +1"), "{lines:?}");
}

/// A standalone speaker's group volume repeats its own volume, so the text
/// output shows only the speaker's; JSON keeps both.
#[test]
fn a_standalone_speakers_group_volume_is_text_noise_but_kept_in_json() {
    let system = grouped();
    let office_group = GroupId::new("RINCON_OFFICE:1");

    let changes = system.iter();
    let mut text = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    system
        .state_manager()
        .set_group_property(&office_group, GroupVolume::new(30));
    assert!(drain(&mut text, &changes).is_empty());

    let changes = system.iter();
    let json = WatchArgs {
        json: true,
        ..Default::default()
    };
    let mut w = watcher(&system, &GlobalFlags::default(), &json);
    system
        .state_manager()
        .set_group_property(&office_group, GroupVolume::new(31));
    assert_eq!(drain(&mut w, &changes).len(), 1);
}

/// Flags narrow what is shown, never reveal it: with no `-p`, every property
/// is watched, including the rarely changing ones.
#[test]
fn every_property_is_watched_by_default() {
    let system = grouped();
    let w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    for key in [
        WatchKey::Position,
        WatchKey::SleepTimer,
        WatchKey::GroupVolumeChangeable,
    ] {
        assert!(w.watches.holds(&id(LR), key), "{key:?}");
    }
}

/// Events wait for the stream to go quiet, so each is judged against the state
/// after the whole burst has landed.
#[test]
fn events_are_held_until_the_stream_goes_quiet() {
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    system
        .state_manager()
        .set_property(&id(OFFICE), Volume::new(20));

    let mut out = Vec::new();
    for event in changes.try_iter() {
        w.push(event, &mut out).expect("writes");
    }
    assert!(out.is_empty(), "printed before the burst ended");
    w.flush(&mut out).expect("writes");
    assert_eq!(String::from_utf8(out).expect("utf-8").lines().count(), 1);
}

/// A speaker joining a group reports `playing` an `x-rincon:` track before the
/// topology says it joined. Its own transport is noise; the coordinator's is
/// the one that counts.
#[test]
fn a_speaker_following_another_does_not_report_playback() {
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let follower = CurrentTrack::new().with_uri(format!("x-rincon:{LR}"));
    let state = system.state_manager();
    state.set_property(&id(OFFICE), follower);
    state.set_property(&id(OFFICE), PlaybackState::Playing);

    assert_eq!(drain(&mut w, &changes), Vec::<String>::new());
}

/// A filter decides what prints, not what is remembered: a group a speaker
/// rejoins shows its volume moving from where it really was.
#[test]
fn values_hidden_by_the_filter_still_count_as_previous() {
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let state = system.state_manager();

    // A view that leaves Living Room out, as `-s Kitchen` does while Kitchen is
    // out of its group.
    w.filter = Filter::Speaker(id(OFFICE));
    state.set_property(&id(LR), Volume::new(20));
    assert_eq!(drain(&mut w, &changes), Vec::<String>::new());

    w.filter = Filter::All;
    state.set_property(&id(LR), Volume::new(25));
    assert_eq!(drain(&mut w, &changes), ["Living Room volume 20 → 25"]);
}

// --- --diagnostics --------------------------------------------------------

/// `--diagnostics --initial`: each variable's first report is a silent
/// baseline otherwise, and these tests feed one report per variable.
fn diag_args() -> WatchArgs {
    WatchArgs {
        diagnostics: true,
        initial: true,
        ..Default::default()
    }
}

/// A raw variable from `speaker`'s NOTIFY, as the SDK reports it.
fn raw_event(speaker: &str, raw: RawVariable) -> ChangeEvent {
    raw_event_at(speaker, raw, Instant::now())
}

fn raw_event_at(speaker: &str, raw: RawVariable, at: Instant) -> ChangeEvent {
    ChangeEvent::new(
        id(speaker),
        PropertyChange::Diagnostic(raw),
        sonos_sdk::WriteStamp::observed_at(sonos_sdk::ChangeSource::Event, at),
    )
}

/// A variable of the service that carries `P`.
fn raw<P: sonos_sdk::SonosProperty>(variable: &str, value: &str) -> RawVariable {
    RawVariable::new(P::SERVICE, variable, value)
}

fn rendering(variable: &str, value: &str) -> RawVariable {
    raw::<Volume>(variable, value)
}
fn transport(variable: &str, value: &str) -> RawVariable {
    raw::<PlaybackState>(variable, value)
}
fn topology(variable: &str, value: &str) -> RawVariable {
    raw::<sonos_sdk::RoomName>(variable, value)
}

fn push_all(w: &mut Watcher, events: Vec<ChangeEvent>) -> Vec<String> {
    let mut out = Vec::new();
    for event in events {
        w.push(event, &mut out).expect("writes");
    }
    w.flush(&mut out).expect("writes");
    String::from_utf8(out)
        .expect("utf-8")
        .lines()
        .map(|l| l[10..].split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn diagnostics_watch_every_speaker_only_when_asked() {
    let system = grouped();
    let state = system.state_manager();
    let _off = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    assert!(!state.is_watched(&id(KITCHEN), RawVariable::KEY));
    let on = watcher(&system, &GlobalFlags::default(), &diag_args());
    for speaker in [LR, KITCHEN, OFFICE] {
        assert!(
            state.is_watched(&id(speaker), RawVariable::KEY),
            "{speaker}"
        );
    }
    // The property watches stay: diagnostics only report their NOTIFYs.
    assert!(on.watches.holds(&id(KITCHEN), WatchKey::Volume));
    drop(on);
    assert!(!state.is_watched(&id(KITCHEN), RawVariable::KEY));
}

#[test]
fn a_raw_variable_prints_under_diag() {
    let system = grouped();
    let mut w = watcher(&system, &GlobalFlags::default(), &diag_args());
    let lines = push_all(
        &mut w,
        vec![raw_event(OFFICE, rendering("SubPolarity", "0"))],
    );
    assert_eq!(lines, ["Office diag RenderingControl/SubPolarity 0"]);
}

#[test]
fn without_the_flag_raw_variables_are_not_printed() {
    let system = grouped();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let lines = push_all(
        &mut w,
        vec![raw_event(OFFICE, rendering("SubPolarity", "0"))],
    );
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn diagnostics_are_added_to_a_property_selection() {
    let system = grouped();
    let args = WatchArgs {
        properties: vec![WatchKey::Volume],
        ..diag_args()
    };
    let mut w = watcher(&system, &GlobalFlags::default(), &args);
    let lines = push_all(
        &mut w,
        vec![raw_event(OFFICE, transport("CurrentPlayMode", "NORMAL"))],
    );
    assert_eq!(lines, ["Office diag AVTransport/CurrentPlayMode NORMAL"]);
}

#[test]
fn a_members_own_transport_variable_is_not_dropped_like_its_playback() {
    let system = grouped();
    let mut w = watcher(&system, &GlobalFlags::default(), &diag_args());
    let lines = push_all(
        &mut w,
        vec![
            raw_event(KITCHEN, transport("TransportState", "PLAYING")),
            raw_event(LR, transport("TransportState", "PLAYING")),
        ],
    );
    assert_eq!(
        lines,
        [
            "Kitchen diag AVTransport/TransportState PLAYING",
            "Living Room +1 diag AVTransport/TransportState PLAYING",
        ]
    );
}

#[test]
fn speaker_filter_narrows_diagnostics() {
    let system = grouped();
    let global = GlobalFlags {
        speaker: Some("Kitchen".into()),
        ..Default::default()
    };
    let mut w = watcher(&system, &global, &diag_args());
    let lines = push_all(
        &mut w,
        vec![
            raw_event(KITCHEN, rendering("SubPolarity", "0")),
            raw_event(LR, rendering("SubPolarity", "0")),
            raw_event(OFFICE, rendering("SubPolarity", "0")),
            raw_event(LR, transport("CurrentPlayMode", "NORMAL")),
            raw_event(OFFICE, transport("CurrentPlayMode", "NORMAL")),
            raw_event(OFFICE, topology("ZoneGroupState", "<ZoneGroups/>")),
            raw_event(KITCHEN, topology("ZoneGroupState", "<ZoneGroups/>")),
        ],
    );
    assert_eq!(
        lines,
        [
            "Kitchen diag RenderingControl/SubPolarity 0",
            "Living Room +1 diag AVTransport/CurrentPlayMode NORMAL",
            "Kitchen diag ZoneGroupTopology/ZoneGroupState <ZoneGroups/>",
        ]
    );
}

#[test]
fn group_filter_narrows_diagnostics() {
    let system = grouped();
    let global = GlobalFlags {
        group: Some("Office".into()),
        ..Default::default()
    };
    let mut w = watcher(&system, &global, &diag_args());
    let lines = push_all(
        &mut w,
        vec![
            raw_event(KITCHEN, rendering("SubPolarity", "0")),
            raw_event(LR, transport("CurrentPlayMode", "NORMAL")),
            raw_event(OFFICE, rendering("SubPolarity", "0")),
        ],
    );
    assert_eq!(lines, ["Office diag RenderingControl/SubPolarity 0"]);
}

/// A speaker that started out polling sends its first NOTIFY long after
/// startup, carrying every variable of the service. Those first reports are a
/// baseline whenever they arrive; only `--initial` prints them.
#[test]
fn diagnostic_first_reports_are_a_baseline_whenever_they_arrive_unless_initial() {
    let system = grouped();
    let late = Instant::now() + Duration::from_secs(120);
    let args = WatchArgs {
        diagnostics: true,
        ..Default::default()
    };
    let mut w = watcher(&system, &GlobalFlags::default(), &args);
    let lines = push_all(
        &mut w,
        vec![
            raw_event_at(OFFICE, rendering("SubPolarity", "0"), late),
            raw_event_at(OFFICE, rendering("Bass", "0"), late),
            raw_event_at(OFFICE, rendering("SubPolarity", "1"), late),
        ],
    );
    assert_eq!(lines, ["Office diag RenderingControl/SubPolarity 1"]);

    // Typed properties keep their settle window: with none, a first value is
    // a change.
    system
        .state_manager()
        .set_property(&id(OFFICE), Volume::new(30));
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &args);
    system
        .state_manager()
        .set_property(&id(OFFICE), Volume::new(25));
    assert_eq!(drain(&mut w, &changes), ["Office volume 25"]);

    let mut w = watcher(&system, &GlobalFlags::default(), &diag_args());
    let lines = push_all(
        &mut w,
        vec![raw_event_at(OFFICE, rendering("SubPolarity", "0"), late)],
    );
    assert_eq!(lines, ["Office diag RenderingControl/SubPolarity 0"]);
}

#[test]
fn diagnostic_json_carries_the_variable_whole() {
    let system = grouped();
    let args = WatchArgs {
        json: true,
        ..diag_args()
    };
    let mut w = watcher(&system, &GlobalFlags::default(), &args);
    let long = "<ZoneGroupState>".to_string() + &"x".repeat(6000);
    let mut out = Vec::new();
    w.push(
        raw_event(LR, transport("CurrentPlayMode", "NORMAL")),
        &mut out,
    )
    .unwrap();
    w.push(
        raw_event(OFFICE, topology("ZoneGroupState", &long)),
        &mut out,
    )
    .unwrap();
    w.flush(&mut out).unwrap();
    let lines: Vec<serde_json::Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("JSON line"))
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["v"], 1);
    assert_eq!(lines[0]["type"], "diagnostic");
    assert_eq!(lines[0]["group"]["name"], "Living Room");
    assert_eq!(
        lines[0]["value"],
        serde_json::json!({"service": "AVTransport", "variable": "CurrentPlayMode", "channel": null, "value": "NORMAL"})
    );
    assert!(lines[0]["previous"].is_null());
    assert_eq!(lines[1]["speaker"]["name"], "Office");
    assert!(lines[1].get("group").is_none());
    assert_eq!(lines[1]["value"]["value"], long.as_str());
}

#[test]
fn every_key_is_at_least_as_wide_as_the_diag_label() {
    // The key column is sized from the shown keys alone.
    for key in WatchKey::value_variants() {
        assert!(key.key().len() >= render::DIAG_LABEL.len(), "{key:?}");
    }
}

// --- properties added in sonos-sdk 0.15 -------------------------------------

/// The speaker household values are watched through: the lowest id.
const HOUSEHOLD_VIA: &str = KITCHEN;

fn json_args() -> WatchArgs {
    WatchArgs {
        json: true,
        ..Default::default()
    }
}

/// Every JSON line printed for the pending changes.
fn drain_json(w: &mut Watcher, changes: &sonos_sdk::ChangeIterator) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    for event in changes.try_iter() {
        w.push(event, &mut out).expect("writes");
    }
    w.flush(&mut out).expect("writes");
    String::from_utf8(out)
        .expect("utf-8")
        .lines()
        .map(|l| serde_json::from_str(l).expect("JSON line"))
        .collect()
}

#[test]
fn new_keys_are_watched_at_their_level() {
    let system = grouped();
    let w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    // A speaker's own: every speaker, members too.
    for key in [
        WatchKey::StatusLight,
        WatchKey::Balance,
        WatchKey::SoftwareVersion,
        WatchKey::BondedSet,
        WatchKey::Trueplay,
    ] {
        for speaker in [LR, KITCHEN, OFFICE] {
            assert!(w.watches.holds(&id(speaker), key), "{key:?} on {speaker}");
        }
    }
    // The coordinator's: coordinators only.
    for key in [
        WatchKey::NextTrack,
        WatchKey::AlarmRunning,
        WatchKey::SnoozeRunning,
        WatchKey::QueuePosition,
        WatchKey::ValidPlayModes,
    ] {
        assert!(w.watches.holds(&id(LR), key), "{key:?}");
        assert!(w.watches.holds(&id(OFFICE), key), "{key:?}");
        assert!(!w.watches.holds(&id(KITCHEN), key), "{key:?}");
    }
    // The group's: through the group, filed under its coordinator.
    assert!(w.watches.holds(&id(LR), WatchKey::GroupName));
    assert!(!w.watches.holds(&id(KITCHEN), WatchKey::GroupName));
    // The household's: once, under no speaker.
    for key in [
        WatchKey::Alarms,
        WatchKey::Favorites,
        WatchKey::Playlists,
        WatchKey::SoftwareUpdate,
    ] {
        assert!(w.watches.holds(&track::household(), key), "{key:?}");
        for speaker in [LR, KITCHEN, OFFICE] {
            assert!(!w.watches.holds(&id(speaker), key), "{key:?} on {speaker}");
        }
    }
}

/// `queue` carries every track on each edit, so it is the one key left out
/// of the default set; `-p queue` asks for it.
#[test]
fn the_queue_is_watched_only_when_asked_for() {
    let system = grouped();
    let w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    assert!(!w.watches.holds(&id(LR), WatchKey::Queue));
    assert!(!w.shown.contains("queue"));
    let args = WatchArgs {
        properties: vec![WatchKey::Queue],
        ..Default::default()
    };
    let w = watcher(&system, &GlobalFlags::default(), &args);
    assert!(w.watches.holds(&id(LR), WatchKey::Queue));
    assert!(!w.watches.holds(&id(KITCHEN), WatchKey::Queue));
}

#[test]
fn every_key_but_the_queue_is_in_the_default_set() {
    use clap::ValueEnum;
    let system = grouped();
    let w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    for key in WatchKey::value_variants() {
        assert_eq!(
            w.shown.contains(key.key()),
            *key != WatchKey::Queue,
            "{key:?}"
        );
    }
}

/// A Sonos One has no HTControl or AudioIn, so those keys are skipped on it
/// without a warning; a Playbar and a Connect:Amp have them.
#[test]
fn model_only_keys_are_watched_only_where_the_speaker_has_them() {
    let system = grouped_models(["Sonos Playbar", "Sonos One", "Sonos Connect:Amp"]);
    let w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let theater = [
        WatchKey::OpticalConnected,
        WatchKey::IrRepeater,
        WatchKey::LedFeedback,
    ];
    let line_in = [WatchKey::LineInConnected, WatchKey::LineInLevel];
    for key in theater {
        assert!(w.watches.holds(&id(LR), key), "{key:?}");
        assert!(!w.watches.holds(&id(KITCHEN), key), "{key:?}");
        assert!(!w.watches.holds(&id(OFFICE), key), "{key:?}");
    }
    for key in line_in {
        assert!(w.watches.holds(&id(OFFICE), key), "{key:?}");
        assert!(!w.watches.holds(&id(KITCHEN), key), "{key:?}");
        assert!(!w.watches.holds(&id(LR), key), "{key:?}");
    }
    // The skipped keys are still shown wherever a speaker has them.
    assert!(w.shown.contains("ir_repeater") && w.shown.contains("line_in_level"));
}

#[test]
fn a_speakers_new_settings_print_under_the_speaker() {
    use sonos_sdk::{IrRepeater, LineInLevel, StatusLight};
    let system = grouped_models(["Sonos Playbar", "Sonos One", "Sonos Connect:Amp"]);
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let state = system.state_manager();
    state.set_property(&id(KITCHEN), StatusLight::new(false));
    state.set_property(&id(LR), IrRepeater::Off);
    state.set_property(&id(OFFICE), LineInLevel::new(1, 1));
    state.set_property(&id(OFFICE), LineInLevel::new(4, 4));

    assert_eq!(
        drain(&mut w, &changes),
        [
            "Kitchen status_light off",
            "Living Room ir_repeater off",
            "Office line_in_level 1",
            "Office line_in_level 1 → 4",
        ]
    );
}

#[test]
fn a_coordinators_new_playback_values_print_once_under_the_group() {
    use sonos_sdk::{AlarmRunning, NextTrack, QueuePosition};
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let state = system.state_manager();
    state.set_property(&id(LR), AlarmRunning::new(true));
    // Written through the member: the SDK stores it on the coordinator.
    state.set_property(&id(KITCHEN), QueuePosition::new(3, 12));
    state.set_property(
        &id(LR),
        NextTrack::new()
            .with_title("House of Cards")
            .with_artist("Radiohead"),
    );

    let mut lines = drain(&mut w, &changes);
    // A member's own report of a coordinator value is dropped too.
    let mut out = Vec::new();
    w.push(
        ChangeEvent::new(
            id(KITCHEN),
            PropertyChange::AlarmRunning(AlarmRunning::new(false)),
            sonos_sdk::WriteStamp::now(sonos_sdk::ChangeSource::Event),
        ),
        &mut out,
    )
    .unwrap();
    w.flush(&mut out).unwrap();
    assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
    lines.sort();
    assert_eq!(
        lines,
        [
            "Living Room +1 alarm_running running",
            "Living Room +1 next_track Radiohead - House of Cards",
            "Living Room +1 queue_position track 3 of 12",
        ]
    );
}

#[test]
fn group_name_prints_under_the_group() {
    use sonos_sdk::GroupName;
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    system.state_manager().set_group_property(
        &GroupId::new("RINCON_LR:1"),
        GroupName::new("Living Room + 1"),
    );
    assert_eq!(
        drain(&mut w, &changes),
        ["Living Room +1 group_name Living Room + 1"]
    );
}

fn two_alarms() -> sonos_sdk::Alarms {
    let alarm = |n: u32, enabled: bool| {
        let mut a = sonos_sdk::Alarm::new(n, id(LR));
        a.enabled = enabled;
        a.volume = 25;
        a
    };
    sonos_sdk::Alarms::new(vec![alarm(1, true), alarm(2, false)])
}

#[test]
fn household_values_print_once_labelled_with_the_household() {
    use sonos_sdk::{Favorite, Favorites, Playlists};
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let state = system.state_manager();
    state.set_property(&id(HOUSEHOLD_VIA), two_alarms());
    state.set_property(
        &id(HOUSEHOLD_VIA),
        Favorites::new(vec![Favorite::new("FV:2/1", "KEXP")]),
    );
    state.set_property(&id(HOUSEHOLD_VIA), Playlists::default());
    assert_eq!(
        drain(&mut w, &changes),
        [
            "household alarms 2 alarms (1 enabled)",
            "household favorites 1 favorite",
            "household playlists no playlists",
        ]
    );

    // The same list reported through other speakers is not printed again.
    let stamp = sonos_sdk::WriteStamp::now(sonos_sdk::ChangeSource::Event);
    let lines = push_all(
        &mut w,
        [LR, OFFICE, KITCHEN]
            .iter()
            .map(|s| ChangeEvent::new(id(s), PropertyChange::Alarms(two_alarms()), stamp))
            .collect(),
    );
    assert!(lines.is_empty(), "{lines:?}");
}

#[test]
fn household_values_pass_the_speaker_and_group_filters() {
    for global in [
        GlobalFlags {
            speaker: Some("Office".into()),
            ..Default::default()
        },
        GlobalFlags {
            group: Some("Living Room".into()),
            ..Default::default()
        },
    ] {
        let system = grouped();
        let changes = system.iter();
        let mut w = watcher(&system, &global, &WatchArgs::default());
        system
            .state_manager()
            .set_property(&id(HOUSEHOLD_VIA), two_alarms());
        assert_eq!(
            drain(&mut w, &changes),
            ["household alarms 2 alarms (1 enabled)"],
            "{global:?}"
        );
    }
}

#[test]
fn household_json_lines_carry_a_household_object_and_the_whole_list() {
    let system = grouped();
    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &json_args());
    system
        .state_manager()
        .set_property(&id(HOUSEHOLD_VIA), two_alarms());
    let lines = drain_json(&mut w, &changes);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let v = &lines[0];
    assert_eq!(v["v"], 1);
    assert_eq!(v["type"], "alarms");
    assert!(v.get("speaker").is_none(), "{v}");
    assert!(v.get("group").is_none(), "{v}");
    assert_eq!(
        v["household"],
        serde_json::json!({"via": {"id": KITCHEN, "name": "Kitchen"}})
    );
    assert_eq!(v["value"].as_array().unwrap().len(), 2);
    assert_eq!(v["value"][0]["volume"], 25);
    assert!(v["previous"].is_null());
}

#[test]
fn software_update_counts_the_speakers_behind() {
    use sonos_sdk::{SoftwareUpdate, SoftwareVersion, UpdateItem};
    let system = grouped();
    let state = system.state_manager();
    state.set_property(&id(LR), SoftwareVersion::new("98.1-83231"));
    state.set_property(&id(KITCHEN), SoftwareVersion::new("92.0-71170"));
    state.set_property(&id(OFFICE), SoftwareVersion::new("92.0-71170"));

    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &WatchArgs::default());
    let offered = SoftwareUpdate::new(UpdateItem::new("98.1-83231"));
    state.set_property(&id(HOUSEHOLD_VIA), offered.clone());
    assert_eq!(
        drain(&mut w, &changes),
        ["household software_update update 98.1-83231 available, 2 speakers behind"]
    );

    let changes = system.iter();
    let mut w = watcher(&system, &GlobalFlags::default(), &json_args());
    state.set_property(&id(HOUSEHOLD_VIA), SoftwareUpdate::none());
    state.set_property(&id(HOUSEHOLD_VIA), offered);
    let lines = drain_json(&mut w, &changes);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[1]["value"]["available"]["version"], "98.1-83231");
    assert_eq!(
        lines[1]["value"]["behind"],
        serde_json::json!([
            {"id": KITCHEN, "name": "Kitchen"},
            {"id": OFFICE, "name": "Office"},
        ])
    );
    assert!(lines[1]["previous"]["available"].is_null());
}

#[test]
fn new_keys_can_be_selected_alone() {
    use sonos_sdk::{SoftwareVersion, StatusLight};
    let system = grouped();
    let changes = system.iter();
    let args = WatchArgs {
        properties: vec![WatchKey::Alarms, WatchKey::StatusLight],
        ..Default::default()
    };
    let mut w = watcher(&system, &GlobalFlags::default(), &args);
    let state = system.state_manager();
    state.set_property(&id(OFFICE), StatusLight::new(true));
    state.set_property(&id(OFFICE), SoftwareVersion::new("92.0-71170"));
    state.set_property(&id(HOUSEHOLD_VIA), two_alarms());
    assert_eq!(
        drain(&mut w, &changes),
        [
            "Office status_light on",
            "household alarms 2 alarms (1 enabled)"
        ]
    );
    assert!(!w.watches.holds(&track::household(), WatchKey::Favorites));
}
