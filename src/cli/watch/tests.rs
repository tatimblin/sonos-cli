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

/// Living Room coordinating Kitchen; Office on its own.
fn grouped() -> SonosSystem {
    let device = |id: &str, name: &str, ip: &str| Device {
        id: id.to_string(),
        name: name.to_string(),
        room_name: name.to_string(),
        ip_address: ip.to_string(),
        port: 1400,
        model_name: "Sonos One".to_string(),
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
    let follower = CurrentTrack {
        uri: Some(format!("x-rincon:{LR}")),
        ..CurrentTrack::new()
    };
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
