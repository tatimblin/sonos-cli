//! Turning one change into one line, as text or as JSON.
//!
//! Pure: callers resolve names and topology first, so every output here can be
//! tested without a speaker.

use chrono::{DateTime, Local, SecondsFormat, Utc};
use serde_json::{json, Map, Value};
use sonos_sdk::{PlayMode, PlaybackState, PropertyChange, RawVariable, SurroundMode};

use super::track::diag_name;
use crate::cli::{format_time_ms, track_display};

/// Version of the JSON line schema. Bump on any change a consumer could notice.
pub const SCHEMA_VERSION: u64 = 1;

/// The key column of a raw-variable line in the text output. JSON uses the
/// SDK key, `diagnostic`.
pub const DIAG_LABEL: &str = "diag";

/// The most characters of a raw value the text output shows. `ZoneGroupState`
/// runs to kilobytes; `--json` carries every value whole.
pub const DIAG_VALUE_WIDTH: usize = 80;

/// A speaker, as the output names it.
#[derive(Debug, Clone)]
pub struct Who {
    pub id: String,
    pub name: String,
}

/// The group an event belongs to: named by its coordinator, with the number of
/// other members.
#[derive(Debug, Clone)]
pub struct GroupRef {
    pub id: String,
    pub name: String,
    pub others: usize,
}

/// One side of a group-membership change, with the group resolved to a name.
#[derive(Debug, Clone)]
pub struct Membership {
    pub group_id: String,
    pub group_name: String,
    pub is_coordinator: bool,
    pub others: usize,
}

/// Everything one output line says.
pub struct Line<'a> {
    pub time: DateTime<Utc>,
    pub key: &'static str,
    pub speaker: Who,
    /// Set for coordinator and group properties; `speaker` is then the
    /// coordinator.
    pub group: Option<GroupRef>,
    pub value: &'a PropertyChange,
    pub previous: Option<&'a PropertyChange>,
    /// For `group_membership`: the group now, and the group before if known.
    pub membership: Option<(Membership, Option<Membership>)>,
}

/// Column widths and whether to color, fixed for a whole run.
pub struct Style {
    pub name_width: usize,
    pub key_width: usize,
    pub color: bool,
}

/// The text line, e.g. `14:03:22  Living Room  volume  32 → 35`.
///
/// `None` for a change this build does not know how to show.
pub fn human(line: &Line, style: &Style) -> Option<String> {
    let value = human_value(line)?;
    let time = line
        .time
        .with_timezone(&Local)
        .format("%H:%M:%S")
        .to_string();
    let time = if style.color {
        format!("\x1b[2m{time}\x1b[0m")
    } else {
        time
    };
    let name = match &line.group {
        Some(g) if g.others > 0 => format!("{} +{}", g.name, g.others),
        Some(g) => g.name.clone(),
        None => line.speaker.name.clone(),
    };
    let key = match line.value {
        PropertyChange::Diagnostic(_) => DIAG_LABEL,
        _ => line.key,
    };
    Some(format!(
        "{time}  {name:<nw$}  {key:<kw$}  {value}",
        nw = style.name_width,
        kw = style.key_width,
    ))
}

fn human_value(line: &Line) -> Option<String> {
    if let Some((now, before)) = &line.membership {
        return Some(membership_text(now, before.as_ref()));
    }
    let new = text(line.value)?;
    match line
        .previous
        .filter(|_| is_level(line.value))
        .and_then(text)
    {
        Some(old) => Some(format!("{old} → {new}")),
        None => Some(new),
    }
}

fn membership_text(now: &Membership, before: Option<&Membership>) -> String {
    match (now.is_coordinator, now.others) {
        (false, _) => format!("joined {}", now.group_name),
        (true, 0) => match before {
            Some(b) if !b.is_coordinator => format!("left {}", b.group_name),
            _ => "standalone".to_string(),
        },
        (true, 1) => "coordinator, +1 member".to_string(),
        (true, n) => format!("coordinator, +{n} members"),
    }
}

/// Numbers show `previous → new`; states show only the new state.
fn is_level(change: &PropertyChange) -> bool {
    matches!(
        change,
        PropertyChange::Volume(_)
            | PropertyChange::Bass(_)
            | PropertyChange::Treble(_)
            | PropertyChange::SubLevel(_)
            | PropertyChange::SurroundLevel(_)
            | PropertyChange::MusicSurroundLevel(_)
            | PropertyChange::AudioDelay(_)
            | PropertyChange::GroupVolume(_)
    )
}

fn signed(v: i8) -> String {
    if v > 0 {
        format!("+{v}")
    } else {
        v.to_string()
    }
}

fn on_off(on: bool) -> String {
    if on { "on" } else { "off" }.to_string()
}

fn muted(on: bool) -> String {
    if on { "muted" } else { "unmuted" }.to_string()
}

fn text(change: &PropertyChange) -> Option<String> {
    Some(match change {
        PropertyChange::Volume(v) => v.0.to_string(),
        PropertyChange::Mute(v) => muted(v.0),
        PropertyChange::Bass(v) => signed(v.0),
        PropertyChange::Treble(v) => signed(v.0),
        PropertyChange::Loudness(v) => on_off(v.0),
        PropertyChange::SubEnabled(v) => on_off(v.0),
        PropertyChange::SubLevel(v) => signed(v.0),
        PropertyChange::SurroundEnabled(v) => on_off(v.0),
        PropertyChange::SurroundLevel(v) => signed(v.0),
        PropertyChange::MusicSurroundLevel(v) => signed(v.0),
        PropertyChange::SurroundMode(m) => surround_mode(m).to_string(),
        PropertyChange::NightMode(v) => on_off(v.0),
        PropertyChange::SpeechEnhancement(v) => on_off(v.is_on()),
        PropertyChange::AudioDelay(v) => v.0.to_string(),
        PropertyChange::PlaybackState(s) => playback(s).to_string(),
        PropertyChange::Position(p) => position(p.position_ms, p.duration_ms),
        PropertyChange::CurrentTrack(t) => track_display(t),
        PropertyChange::PlayMode(m) => play_mode(m).replace('_', "-"),
        PropertyChange::CrossfadeMode(v) => on_off(v.0),
        PropertyChange::SleepTimer(t) => match t.remaining_ms {
            Some(ms) => format!("{} left", format_time_ms(ms)),
            None => "off".to_string(),
        },
        PropertyChange::GroupVolume(v) => v.0.to_string(),
        PropertyChange::GroupMute(v) => muted(v.0),
        PropertyChange::GroupVolumeChangeable(v) => {
            if v.0 { "adjustable" } else { "fixed" }.to_string()
        }
        // Membership is rendered from the resolved `Line::membership`.
        PropertyChange::GroupMembership(_) => return None,
        PropertyChange::Diagnostic(raw) => {
            format!("{}  {}", diag_name(raw), diag_value(&raw.value))
        }
        other => {
            tracing::debug!("watch: no text form for {}", other.key());
            return None;
        }
    })
}

/// A raw value on one line: control characters (line breaks, tabs, escapes)
/// become spaces, an empty value shows as `""`, and anything past
/// [`DIAG_VALUE_WIDTH`] characters is cut, ending in `…`. Values come from the
/// speaker, track metadata included, so an escape sequence in one must not
/// reach the terminal.
fn diag_value(value: &str) -> String {
    if value.is_empty() {
        return "\"\"".to_string();
    }
    let flat: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if flat.chars().count() <= DIAG_VALUE_WIDTH {
        return flat;
    }
    let mut cut: String = flat.chars().take(DIAG_VALUE_WIDTH - 1).collect();
    cut.push('…');
    cut
}

/// `1:23 / 4:56`. A stream has no duration, and `1:23 / 0:00` would read as an
/// error, so it shows only the time.
fn position(position_ms: u64, duration_ms: u64) -> String {
    if duration_ms == 0 {
        format_time_ms(position_ms)
    } else {
        format!(
            "{} / {}",
            format_time_ms(position_ms),
            format_time_ms(duration_ms)
        )
    }
}

fn playback(state: &PlaybackState) -> &'static str {
    match state {
        PlaybackState::Playing => "playing",
        PlaybackState::Paused => "paused",
        PlaybackState::Stopped => "stopped",
        PlaybackState::Transitioning => "transitioning",
    }
}

fn surround_mode(mode: &SurroundMode) -> &'static str {
    match mode {
        SurroundMode::Ambient => "ambient",
        SurroundMode::Full => "full",
    }
}

fn play_mode(mode: &PlayMode) -> &'static str {
    match mode {
        PlayMode::Normal => "normal",
        PlayMode::RepeatAll => "repeat",
        PlayMode::RepeatOne => "repeat_one",
        PlayMode::Shuffle => "shuffle",
        PlayMode::ShuffleNoRepeat => "shuffle_no_repeat",
        PlayMode::ShuffleRepeatOne => "shuffle_repeat_one",
    }
}

/// The NDJSON line: one compact object, keys in a fixed order.
///
/// `None` for a change this build does not know how to encode.
pub fn json(line: &Line) -> Option<String> {
    let value = match &line.membership {
        Some((now, _)) => membership_json(now),
        None => json_value(line.value)?,
    };
    let previous = match &line.membership {
        Some((_, before)) => before.as_ref().map_or(Value::Null, membership_json),
        None => line.previous.and_then(json_value).unwrap_or(Value::Null),
    };
    let mut obj = Map::new();
    obj.insert("v".into(), json!(SCHEMA_VERSION));
    obj.insert(
        "time".into(),
        json!(line.time.to_rfc3339_opts(SecondsFormat::Millis, true)),
    );
    obj.insert("type".into(), json!(line.key));
    obj.insert(
        "speaker".into(),
        json!({"id": line.speaker.id, "name": line.speaker.name}),
    );
    if let Some(g) = &line.group {
        obj.insert("group".into(), json!({"id": g.id, "name": g.name}));
    }
    obj.insert("value".into(), value);
    obj.insert("previous".into(), previous);
    serde_json::to_string(&Value::Object(obj)).ok()
}

fn membership_json(m: &Membership) -> Value {
    json!({
        "group_id": m.group_id,
        "group_name": m.group_name,
        "is_coordinator": m.is_coordinator,
    })
}

/// The variable as the speaker sent it, value whole. `channel` is `null`
/// except on RenderingControl levels such as `Volume` (`LF`, `RF`).
fn diag_json(raw: &RawVariable) -> Value {
    json!({
        "service": raw.service.name(),
        "variable": raw.variable,
        "channel": raw.channel,
        "value": raw.value,
    })
}

fn json_value(change: &PropertyChange) -> Option<Value> {
    Some(match change {
        PropertyChange::Volume(v) => json!(v.0),
        PropertyChange::Mute(v) => json!(v.0),
        PropertyChange::Bass(v) => json!(v.0),
        PropertyChange::Treble(v) => json!(v.0),
        PropertyChange::Loudness(v) => json!(v.0),
        PropertyChange::SubEnabled(v) => json!(v.0),
        PropertyChange::SubLevel(v) => json!(v.0),
        PropertyChange::SurroundEnabled(v) => json!(v.0),
        PropertyChange::SurroundLevel(v) => json!(v.0),
        PropertyChange::MusicSurroundLevel(v) => json!(v.0),
        PropertyChange::SurroundMode(m) => json!(surround_mode(m)),
        PropertyChange::NightMode(v) => json!(v.0),
        PropertyChange::SpeechEnhancement(v) => json!(v.is_on()),
        PropertyChange::AudioDelay(v) => json!(v.0),
        PropertyChange::PlaybackState(s) => json!(playback(s)),
        PropertyChange::Position(p) => {
            json!({"position_ms": p.position_ms, "duration_ms": p.duration_ms})
        }
        PropertyChange::CurrentTrack(t) => json!({
            "title": t.title,
            "artist": t.artist,
            "album": t.album,
            "album_art_uri": t.album_art_uri,
            "uri": t.uri,
        }),
        PropertyChange::PlayMode(m) => json!(play_mode(m)),
        PropertyChange::CrossfadeMode(v) => json!(v.0),
        PropertyChange::SleepTimer(t) => json!({"remaining_ms": t.remaining_ms}),
        PropertyChange::GroupVolume(v) => json!(v.0),
        PropertyChange::GroupMute(v) => json!(v.0),
        PropertyChange::GroupVolumeChangeable(v) => json!(v.0),
        PropertyChange::GroupMembership(m) => json!({
            "group_id": m.group_id.as_str(),
            "is_coordinator": m.is_coordinator,
        }),
        PropertyChange::Diagnostic(raw) => diag_json(raw),
        other => {
            tracing::debug!("watch: no JSON form for {}", other.key());
            return None;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use sonos_sdk::{Bass, CurrentTrack, GroupVolume, Mute, Volume};

    fn time() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 9, 22, 3, 22).unwrap() + chrono::Duration::milliseconds(481)
    }

    fn style() -> Style {
        Style {
            name_width: 14,
            key_width: 16,
            color: false,
        }
    }

    fn living_room() -> Who {
        Who {
            id: "RINCON_A".into(),
            name: "Living Room".into(),
        }
    }

    fn group(others: usize) -> Option<GroupRef> {
        Some(GroupRef {
            id: "RINCON_A:12".into(),
            name: "Living Room".into(),
            others,
        })
    }

    fn line<'a>(
        key: &'static str,
        value: &'a PropertyChange,
        previous: Option<&'a PropertyChange>,
        group: Option<GroupRef>,
    ) -> Line<'a> {
        Line {
            time: time(),
            key,
            speaker: living_room(),
            group,
            value,
            previous,
            membership: None,
        }
    }

    /// The text after the time column, so tests do not depend on the local zone.
    fn body(line: &Line) -> String {
        human(line, &style()).expect("renders")[10..].to_string()
    }

    fn parsed(line: &Line) -> Value {
        serde_json::from_str(&json(line).expect("encodes")).expect("valid JSON")
    }

    #[test]
    fn volume_shows_previous_and_new() {
        let new = PropertyChange::Volume(Volume::new(35));
        let old = PropertyChange::Volume(Volume::new(32));
        assert_eq!(
            body(&line("volume", &new, Some(&old), None)),
            "Living Room     volume            32 → 35"
        );
    }

    #[test]
    fn unknown_previous_shows_only_the_new_value() {
        let new = PropertyChange::Volume(Volume::new(35));
        assert_eq!(
            body(&line("volume", &new, None, None)),
            "Living Room     volume            35"
        );
    }

    #[test]
    fn bass_is_signed() {
        let new = PropertyChange::Bass(Bass::new(-1));
        let old = PropertyChange::Bass(Bass::new(2));
        assert!(body(&line("bass", &new, Some(&old), None)).ends_with("+2 → -1"));
    }

    #[test]
    fn states_show_only_the_new_state() {
        let new = PropertyChange::Mute(Mute::new(true));
        let old = PropertyChange::Mute(Mute::new(false));
        assert!(body(&line("mute", &new, Some(&old), None)).ends_with("  muted"));
    }

    #[test]
    fn group_events_are_labelled_with_the_group() {
        let new = PropertyChange::PlaybackState(PlaybackState::Playing);
        assert_eq!(
            body(&line("playback_state", &new, None, group(1))),
            "Living Room +1  playback_state    playing"
        );
        let new = PropertyChange::GroupVolume(GroupVolume::new(28));
        let old = PropertyChange::GroupVolume(GroupVolume::new(30));
        assert!(body(&line("group_volume", &new, Some(&old), group(0)))
            .starts_with("Living Room     group_volume"));
    }

    #[test]
    fn current_track_uses_the_shared_track_text() {
        let new = PropertyChange::CurrentTrack(
            CurrentTrack::new()
                .with_title("Reckoner")
                .with_artist("Radiohead"),
        );
        assert!(
            body(&line("current_track", &new, None, group(1))).ends_with("Radiohead - Reckoner")
        );
    }

    fn membership(name: &str, is_coordinator: bool, others: usize) -> Membership {
        Membership {
            group_id: format!("{name}:1"),
            group_name: name.into(),
            is_coordinator,
            others,
        }
    }

    #[test]
    fn membership_reads_as_joined_left_or_standalone() {
        assert_eq!(
            membership_text(&membership("Living Room", false, 1), None),
            "joined Living Room"
        );
        assert_eq!(
            membership_text(
                &membership("Kitchen", true, 0),
                Some(&membership("Living Room", false, 1))
            ),
            "left Living Room"
        );
        assert_eq!(
            membership_text(&membership("Kitchen", true, 0), None),
            "standalone"
        );
        assert_eq!(
            membership_text(&membership("Living Room", true, 2), None),
            "coordinator, +2 members"
        );
    }

    #[test]
    fn color_dims_only_the_time() {
        let new = PropertyChange::Volume(Volume::new(35));
        let l = line("volume", &new, None, None);
        let colored = human(
            &l,
            &Style {
                color: true,
                ..style()
            },
        )
        .unwrap();
        assert!(colored.starts_with("\x1b[2m"));
        assert!(!human(&l, &style()).unwrap().contains('\x1b'));
    }

    #[test]
    fn json_volume_has_exactly_the_schema_keys() {
        let new = PropertyChange::Volume(Volume::new(35));
        let old = PropertyChange::Volume(Volume::new(32));
        let v = parsed(&line("volume", &new, Some(&old), None));
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["v", "time", "type", "speaker", "value", "previous"]);
        assert_eq!(v["v"], 1);
        assert_eq!(v["time"], "2026-12-09T22:03:22.481Z");
        assert_eq!(v["type"], "volume");
        assert_eq!(
            v["speaker"],
            json!({"id": "RINCON_A", "name": "Living Room"})
        );
        assert_eq!(v["value"], 35);
        assert_eq!(v["previous"], 32);
    }

    #[test]
    fn json_group_events_carry_the_group_and_null_previous() {
        let new = PropertyChange::PlaybackState(PlaybackState::Playing);
        let v = parsed(&line("playback_state", &new, None, group(1)));
        assert_eq!(
            v["group"],
            json!({"id": "RINCON_A:12", "name": "Living Room"})
        );
        assert_eq!(v["value"], "playing");
        assert!(v["previous"].is_null());
    }

    #[test]
    fn json_track_is_an_object() {
        let new = PropertyChange::CurrentTrack(
            CurrentTrack::new()
                .with_title("Reckoner")
                .with_artist("Radiohead")
                .with_album("In Rainbows"),
        );
        let v = parsed(&line("current_track", &new, None, group(0)));
        assert_eq!(v["value"]["title"], "Reckoner");
        assert_eq!(v["value"]["album"], "In Rainbows");
        assert!(v["value"]["uri"].is_null());
    }

    #[test]
    fn json_membership_names_both_groups() {
        let value = PropertyChange::Volume(Volume::new(0)); // unused for membership
        let mut l = line("group_membership", &value, None, None);
        l.membership = Some((
            membership("Living Room", false, 1),
            Some(membership("Kitchen", true, 0)),
        ));
        let v = parsed(&l);
        assert_eq!(
            v["value"],
            json!({"group_id": "Living Room:1", "group_name": "Living Room", "is_coordinator": false})
        );
        assert_eq!(v["previous"]["group_name"], "Kitchen");
    }

    #[test]
    fn position_without_a_duration_shows_only_the_time() {
        assert_eq!(position(83_000, 0), "1:23");
        assert_eq!(position(83_000, 296_000), "1:23 / 4:56");
    }

    #[test]
    fn play_mode_text_matches_the_mode_command() {
        // `sonos mode shuffle-no-repeat` and the watch line use the same word.
        let new = PropertyChange::PlayMode(PlayMode::ShuffleNoRepeat);
        assert!(body(&line("play_mode", &new, None, group(0))).ends_with("shuffle-no-repeat"));
    }

    #[test]
    fn speech_enhancement_at_any_level_reads_as_on() {
        // The SDK reports DialogLevel 0-4; newer soundbars use 1-4 for low
        // to max. The watch keeps its on/off text and JSON bool.
        for (level, text, flag) in [(0, "off", false), (1, "on", true), (4, "on", true)] {
            let change = PropertyChange::SpeechEnhancement(sonos_sdk::SpeechEnhancement(level));
            assert_eq!(super::text(&change).as_deref(), Some(text));
            assert_eq!(json_value(&change), Some(json!(flag)));
        }
    }

    fn diagnostic(variable: &str, value: &str) -> PropertyChange {
        use sonos_sdk::SonosProperty;
        PropertyChange::Diagnostic(RawVariable::new(
            <Volume as SonosProperty>::SERVICE,
            variable,
            value,
        ))
    }

    #[test]
    fn a_diagnostic_shows_service_variable_and_value_under_diag() {
        let new = diagnostic("SubPolarity", "0");
        assert_eq!(
            body(&line("diagnostic", &new, None, None)),
            "Living Room     diag              RenderingControl/SubPolarity  0"
        );
        let new = PropertyChange::Diagnostic(
            RawVariable::new(
                <Volume as sonos_sdk::SonosProperty>::SERVICE,
                "Volume",
                "100",
            )
            .with_channel("LF"),
        );
        assert!(body(&line("diagnostic", &new, None, None))
            .ends_with("diag              RenderingControl/Volume[LF]  100"));
    }

    #[test]
    fn a_long_diagnostic_value_is_cut_to_one_line_in_text() {
        let long = format!("<ZoneGroupState>\n{}</ZoneGroupState>", "x".repeat(6000));
        let new = diagnostic("ZoneGroupState", &long);
        let text = body(&line("diagnostic", &new, None, None));
        let value = text.split("ZoneGroupState  ").nth(1).expect("value");
        assert_eq!(value.chars().count(), DIAG_VALUE_WIDTH);
        assert!(value.starts_with("<ZoneGroupState> xxx"), "{value}");
        assert!(value.ends_with("x…"), "{value}");
        assert!(!text.contains('\n'));
        // Exactly the width is not cut.
        let fits = "y".repeat(DIAG_VALUE_WIDTH);
        assert_eq!(diag_value(&fits), fits);
        assert_eq!(diag_value("a\tb"), "a b");
        // No control character reaches the terminal, and none splits the line.
        assert_eq!(diag_value("a\x1b[2Jb\x0bc\x0cd\u{85}e"), "a [2Jb c d e");
        // Cutting counts characters, so multibyte text is never split.
        let wide = "é".repeat(DIAG_VALUE_WIDTH + 5);
        let cut = diag_value(&wide);
        assert_eq!(cut.chars().count(), DIAG_VALUE_WIDTH);
        assert!(cut.ends_with("é…"), "{cut}");
    }

    #[test]
    fn an_empty_diagnostic_value_reads_as_empty_quotes() {
        let new = diagnostic("VirtualLineInGroupID", "");
        assert!(body(&line("diagnostic", &new, None, None)).ends_with("VirtualLineInGroupID  \"\""));
    }

    #[test]
    fn json_diagnostic_carries_the_whole_value() {
        let long = "z".repeat(6000);
        let new = diagnostic("ZoneGroupState", &long);
        let v = parsed(&line("diagnostic", &new, None, None));
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["v", "time", "type", "speaker", "value", "previous"]);
        assert_eq!(v["type"], "diagnostic");
        assert_eq!(
            v["value"],
            json!({"service": "RenderingControl", "variable": "ZoneGroupState", "channel": null, "value": long})
        );
        assert!(v["previous"].is_null());
    }
}
