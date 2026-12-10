//! Turning one change into one line, as text or as JSON.
//!
//! Pure: callers resolve names and topology first, so every output here can be
//! tested without a speaker.

use chrono::{DateTime, Local, SecondsFormat, Utc};
use serde_json::{json, Map, Value};
use sonos_sdk::{
    Alarm, Alarms, Balance, Battery, BondKind, BondedSet, ChannelRole, ChargingState, Favorite,
    FavoriteKind, Favorites, IrRepeater, LineInLevel, MediaSource, NextTrack, PlayMode,
    PlaybackSource, PlaybackState, Playlist, Playlists, PropertyChange, Queue, QueueItem,
    QueuePosition, RawVariable, SoftwareUpdate, SurroundMode, TransportStatus,
};

use super::track::diag_name;
use crate::cli::{format_time_ms, track_display};

/// Version of the JSON line schema. Bump on any change a consumer could notice.
pub const SCHEMA_VERSION: u64 = 1;

/// The key column of a raw-variable line in the text output. JSON uses the
/// SDK key, `diagnostic`.
pub const DIAG_LABEL: &str = "diag";

/// The name column of a household line in the text output. JSON carries a
/// `household` object instead of `speaker`.
pub const HOUSEHOLD_LABEL: &str = "household";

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
    /// The speaker that reported it. For a household value, the speaker it
    /// was read through.
    pub speaker: Who,
    /// A household value (alarms, favorites, playlists, the software
    /// update): labelled with the household rather than a speaker.
    pub household: bool,
    /// Set for coordinator and group properties; `speaker` is then the
    /// coordinator.
    pub group: Option<GroupRef>,
    pub value: &'a PropertyChange,
    pub previous: Option<&'a PropertyChange>,
    /// For `group_membership`: the group now, and the group before if known.
    pub membership: Option<(Membership, Option<Membership>)>,
    /// For `software_update`: the speakers running an older version than the
    /// one offered, or `None` when no speaker's version is known.
    pub behind: Option<Vec<Who>>,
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
        _ if line.household => HOUSEHOLD_LABEL.to_string(),
        Some(g) if g.others > 0 => format!("{} +{}", g.name, g.others),
        Some(g) => g.name.clone(),
        None => line.speaker.name.clone(),
    };
    // Names, titles and status strings all come from the speakers.
    let (name, value) = (one_line(&name), one_line(&value));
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
    if let PropertyChange::SoftwareUpdate(update) = line.value {
        return Some(update_text(update, line.behind.as_deref()));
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
            | PropertyChange::HeightChannelLevel(_)
            | PropertyChange::Balance(_)
            | PropertyChange::LineInLevel(_)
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

fn either(on: bool, yes: &str, no: &str) -> String {
    if on { yes } else { no }.to_string()
}

/// `1 alarm`, `12 favorites`.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn text(change: &PropertyChange) -> Option<String> {
    Some(match change {
        PropertyChange::Volume(v) => v.0.to_string(),
        PropertyChange::Mute(v) => muted(v.0),
        PropertyChange::Bass(v) => signed(v.0),
        PropertyChange::Treble(v) => signed(v.0),
        PropertyChange::Loudness(v) => on_off(v.0),
        PropertyChange::Balance(b) => balance(b),
        PropertyChange::OutputFixed(v) => either(v.0, "fixed", "variable"),
        PropertyChange::Trueplay(v) => on_off(v.0),
        PropertyChange::TrueplayAvailable(v) => either(v.0, "available", "unavailable"),
        PropertyChange::SubEnabled(v) => on_off(v.0),
        PropertyChange::SubLevel(v) => signed(v.0),
        PropertyChange::SurroundEnabled(v) => on_off(v.0),
        PropertyChange::SurroundLevel(v) => signed(v.0),
        PropertyChange::MusicSurroundLevel(v) => signed(v.0),
        PropertyChange::SurroundMode(m) => surround_mode(m).to_string(),
        PropertyChange::NightMode(v) => on_off(v.0),
        PropertyChange::SpeechEnhancement(v) => on_off(v.is_on()),
        PropertyChange::SpeechEnhanceEnabled(v) => on_off(v.0),
        PropertyChange::AudioDelay(v) => v.0.to_string(),
        PropertyChange::HeightChannelLevel(v) => signed(v.0),
        PropertyChange::OpticalConnected(v) => either(v.0, "connected", "disconnected"),
        PropertyChange::IrRepeater(v) => ir_repeater(v).to_string(),
        PropertyChange::LedFeedback(v) => on_off(v.0),
        PropertyChange::LineInConnected(v) => either(v.0, "connected", "disconnected"),
        PropertyChange::LineInLevel(v) => line_in_level(v),
        PropertyChange::StatusLight(v) => on_off(v.0),
        PropertyChange::ButtonLock(v) => either(v.0, "locked", "unlocked"),
        PropertyChange::MicEnabled(v) => on_off(v.0),
        PropertyChange::Battery(b) => battery(b),
        PropertyChange::RoomName(v) => v.0.clone(),
        PropertyChange::SoftwareVersion(v) => v.0.clone(),
        PropertyChange::BondedSet(b) => bonded_set(b),
        PropertyChange::PlaybackState(s) => playback(s).to_string(),
        PropertyChange::Position(p) => position(p.position_ms, p.duration_ms),
        PropertyChange::CurrentTrack(t) => track_display(t),
        PropertyChange::NextTrack(t) if t.is_empty() => "none".to_string(),
        PropertyChange::NextTrack(t) => t.display(),
        PropertyChange::MediaSource(m) => media_source_text(m),
        PropertyChange::QueuePosition(q) => queue_position(q),
        PropertyChange::Queue(q) if q.is_empty() => "empty".to_string(),
        PropertyChange::Queue(q) => count(q.len(), "track", "tracks"),
        PropertyChange::PlayMode(m) => play_mode(m).replace('_', "-"),
        PropertyChange::ValidPlayModes(m) => listed(m.iter()),
        PropertyChange::CrossfadeMode(v) => on_off(v.0),
        PropertyChange::SleepTimer(t) => match t.remaining_ms {
            Some(ms) => format!("{} left", format_time_ms(ms)),
            None => "off".to_string(),
        },
        PropertyChange::TransportActions(a) => listed(a.iter()),
        PropertyChange::TransportStatus(s) => transport_status(s),
        PropertyChange::AlarmRunning(v) => either(v.0, "running", "not running"),
        PropertyChange::SnoozeRunning(v) => either(v.0, "snoozing", "not snoozing"),
        PropertyChange::GroupName(v) => v.0.clone(),
        PropertyChange::GroupVolume(v) => v.0.to_string(),
        PropertyChange::GroupMute(v) => muted(v.0),
        PropertyChange::GroupVolumeChangeable(v) => {
            if v.0 { "adjustable" } else { "fixed" }.to_string()
        }
        PropertyChange::Alarms(a) => alarms_text(a),
        PropertyChange::Favorites(f) if f.is_empty() => "no favorites".to_string(),
        PropertyChange::Favorites(f) => count(f.len(), "favorite", "favorites"),
        PropertyChange::Playlists(p) if p.is_empty() => "no playlists".to_string(),
        PropertyChange::Playlists(p) => count(p.len(), "playlist", "playlists"),
        // Membership is rendered from the resolved `Line::membership`, and the
        // update from `Line::behind`.
        PropertyChange::GroupMembership(_) | PropertyChange::SoftwareUpdate(_) => return None,
        PropertyChange::Diagnostic(raw) => {
            format!("{}  {}", diag_name(raw), diag_value(&raw.value))
        }
        other => {
            tracing::debug!("watch: no text form for {}", other.key());
            return None;
        }
    })
}

/// `text` with each control character (line break, tab, escape) made a
/// space, so a value from a speaker can neither split a line nor send the
/// terminal an escape sequence.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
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
    let flat = one_line(value);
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

/// `center`, or how far the sound is panned: `left 20`, `right 100`.
fn balance(b: &Balance) -> String {
    match b.position() {
        0 => "center".to_string(),
        p if p < 0 => format!("left {}", p.unsigned_abs()),
        p => format!("right {p}"),
    }
}

fn ir_repeater(mode: &IrRepeater) -> &'static str {
    match mode {
        IrRepeater::On => "on",
        IrRepeater::Off => "off",
        _ => "disabled",
    }
}

/// One number when both sides match, as they do unless set apart: `4`, or
/// `4/6` for left and right.
fn line_in_level(level: &LineInLevel) -> String {
    if level.left == level.right {
        level.left.to_string()
    } else {
        format!("{}/{}", level.left, level.right)
    }
}

fn charging(state: &ChargingState) -> &'static str {
    match state {
        ChargingState::Charging => "charging",
        ChargingState::NotCharging => "not_charging",
        _ => "unknown",
    }
}

/// `85%, charging`; the state is left out when the speaker does not say.
fn battery(b: &Battery) -> String {
    match b.charging {
        ChargingState::Charging => format!("{}%, charging", b.level),
        ChargingState::NotCharging => format!("{}%, not charging", b.level),
        _ => format!("{}%", b.level),
    }
}

fn bond_kind(kind: &BondKind) -> &'static str {
    match kind {
        BondKind::Standalone => "standalone",
        BondKind::StereoPair => "stereo_pair",
        BondKind::HomeTheater => "home_theater",
        BondKind::WithSub => "with_sub",
        _ => "other",
    }
}

fn channel_role(role: &ChannelRole) -> &'static str {
    match role {
        ChannelRole::Main => "main",
        ChannelRole::Left => "left",
        ChannelRole::Right => "right",
        ChannelRole::LeftSurround => "left_surround",
        ChannelRole::RightSurround => "right_surround",
        ChannelRole::Sub => "sub",
        _ => "other",
    }
}

/// `standalone`, or the kind of set and each member's role in order:
/// `home theater: main, left surround, right surround, sub`.
fn bonded_set(set: &BondedSet) -> String {
    if !set.is_bonded() {
        return "standalone".to_string();
    }
    let roles: Vec<String> = set
        .members
        .iter()
        .map(|m| channel_role(&m.role()).replace('_', " "))
        .collect();
    format!(
        "{}: {}",
        bond_kind(&set.kind).replace('_', " "),
        roles.join(", ")
    )
}

fn source_name(source: PlaybackSource) -> &'static str {
    match source {
        PlaybackSource::GroupFollower => "group_follower",
        PlaybackSource::Queue => "queue",
        PlaybackSource::Tv => "tv",
        PlaybackSource::LineIn => "line_in",
        PlaybackSource::VirtualLineIn => "app_stream",
        PlaybackSource::Stream => "stream",
        PlaybackSource::Track => "track",
        _ => "other",
    }
}

/// The source's own name when its metadata gives one (`KEXP`), else what
/// kind of source it is (`queue`, `tv`), else the URI.
fn media_source_text(m: &MediaSource) -> String {
    if m.is_empty() {
        return "nothing loaded".to_string();
    }
    if let Some(title) = &m.title {
        return title.clone();
    }
    match m.source() {
        Some(PlaybackSource::Other) | None => m.uri.clone(),
        Some(source) => source_name(source).replace('_', " "),
    }
}

/// `track 3 of 12`; `empty` with nothing queued.
fn queue_position(q: &QueuePosition) -> String {
    match (q.track, q.total) {
        (_, 0) => "empty".to_string(),
        (0, total) => format!("no track of {total}"),
        (track, total) => format!("track {track} of {total}"),
    }
}

/// A device list as it was sent, `none` when empty.
fn listed<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let items: Vec<&str> = items.collect();
    if items.is_empty() {
        "none".to_string()
    } else {
        items.join(", ")
    }
}

/// `ok`, `error_occurred`, or a status this build does not know, as sent.
fn transport_status(status: &TransportStatus) -> String {
    match status {
        TransportStatus::Ok => "ok".to_string(),
        TransportStatus::ErrorOccurred => "error_occurred".to_string(),
        other => other.to_string(),
    }
}

/// `3 alarms (2 enabled)`; `no alarms`.
fn alarms_text(alarms: &Alarms) -> String {
    if alarms.is_empty() {
        return "no alarms".to_string();
    }
    let enabled = alarms.iter().filter(|a| a.enabled).count();
    format!(
        "{} ({enabled} enabled)",
        count(alarms.len(), "alarm", "alarms")
    )
}

/// `update 98.1-83231 available`, saying how many speakers run an older
/// version when their versions are known.
fn update_text(update: &SoftwareUpdate, behind: Option<&[Who]>) -> String {
    let Some(item) = &update.available else {
        return "no update".to_string();
    };
    match behind.map(<[Who]>::len) {
        None => format!("update {} available", item.version),
        Some(0) => format!("{}, every speaker has it", item.version),
        Some(n) => format!(
            "update {} available, {} behind",
            item.version,
            count(n, "speaker", "speakers")
        ),
    }
}

/// The NDJSON line: one compact object, keys in a fixed order.
///
/// `None` for a change this build does not know how to encode.
pub fn json(line: &Line) -> Option<String> {
    let value = match (&line.membership, line.value) {
        (Some((now, _)), _) => membership_json(now),
        (None, PropertyChange::SoftwareUpdate(update)) => {
            update_json(update, line.behind.as_deref())
        }
        (None, value) => json_value(value)?,
    };
    let previous = match (&line.membership, line.previous) {
        (Some((_, before)), _) => before.as_ref().map_or(Value::Null, membership_json),
        // Who was behind then is not known, so the previous update has none.
        (None, Some(PropertyChange::SoftwareUpdate(update))) => update_json(update, None),
        (None, previous) => previous.and_then(json_value).unwrap_or(Value::Null),
    };
    let mut obj = Map::new();
    obj.insert("v".into(), json!(SCHEMA_VERSION));
    obj.insert(
        "time".into(),
        json!(line.time.to_rfc3339_opts(SecondsFormat::Millis, true)),
    );
    obj.insert("type".into(), json!(line.key));
    let who = json!({"id": line.speaker.id, "name": line.speaker.name});
    if line.household {
        obj.insert("household".into(), json!({ "via": who }));
    } else {
        obj.insert("speaker".into(), who);
    }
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

fn who_json(who: &Who) -> Value {
    json!({"id": who.id, "name": who.name})
}

/// `{"available": {...} | null, "behind": [...] | null}`.
fn update_json(update: &SoftwareUpdate, behind: Option<&[Who]>) -> Value {
    json!({
        "available": update.available.as_ref().map(|item| json!({
            "version": item.version,
            "kind": item.kind,
            "url": item.url,
        })),
        "behind": behind.map(|b| b.iter().map(who_json).collect::<Vec<_>>()),
    })
}

fn track_json(
    title: &Option<String>,
    artist: &Option<String>,
    album: &Option<String>,
    album_art_uri: &Option<String>,
    uri: &Option<String>,
) -> Value {
    json!({
        "title": title,
        "artist": artist,
        "album": album,
        "album_art_uri": album_art_uri,
        "uri": uri,
    })
}

fn next_track_json(t: &NextTrack) -> Value {
    track_json(&t.title, &t.artist, &t.album, &t.album_art_uri, &t.uri)
}

fn queue_item_json(item: &QueueItem) -> Value {
    json!({
        "position": item.position,
        "title": item.title,
        "artist": item.artist,
        "album": item.album,
        "album_art_uri": item.album_art_uri,
        "uri": item.uri,
        "duration_ms": item.duration_ms,
    })
}

fn queue_json(q: &Queue) -> Value {
    json!({
        "update_id": q.update_id(),
        "tracks": q.iter().map(queue_item_json).collect::<Vec<_>>(),
    })
}

/// An alarm without its DIDL-Lite program metadata, which is a document of
/// its own; `program_uri` says what it plays.
fn alarm_json(a: &Alarm) -> Value {
    json!({
        "id": a.id,
        "start_time": a.start_time,
        "duration": a.duration,
        "recurrence": a.recurrence.to_string(),
        "enabled": a.enabled,
        "room": a.room.as_str(),
        "program_uri": a.program_uri,
        "play_mode": a.play_mode.as_ref().map(play_mode),
        "volume": a.volume,
        "include_linked_zones": a.include_linked_zones,
    })
}

fn alarms_json(alarms: &Alarms) -> Value {
    Value::Array(alarms.iter().map(alarm_json).collect())
}

fn favorite_kind(kind: &FavoriteKind) -> String {
    match kind {
        FavoriteKind::InstantPlay => "instant_play".to_string(),
        FavoriteKind::Shortcut => "shortcut".to_string(),
        FavoriteKind::Other(value) => value.clone(),
        _ => "other".to_string(),
    }
}

/// A favorite without its DIDL-Lite metadata, as for alarms.
fn favorite_json(f: &Favorite) -> Value {
    json!({
        "id": f.id,
        "title": f.title,
        "uri": f.uri,
        "album_art_uri": f.album_art_uri,
        "description": f.description,
        "kind": f.kind.as_ref().map(favorite_kind),
    })
}

fn favorites_json(favorites: &Favorites) -> Value {
    Value::Array(favorites.iter().map(favorite_json).collect())
}

fn playlist_json(p: &Playlist) -> Value {
    json!({
        "id": p.id,
        "title": p.title,
        "uri": p.uri,
        "album_art_uri": p.album_art_uri,
    })
}

fn playlists_json(playlists: &Playlists) -> Value {
    Value::Array(playlists.iter().map(playlist_json).collect())
}

fn bonded_set_json(set: &BondedSet) -> Value {
    json!({
        "kind": bond_kind(&set.kind),
        "members": set.members.iter().map(|m| json!({
            "id": m.id.as_str(),
            "channels": m.channels,
            "role": channel_role(&m.role()),
        })).collect::<Vec<_>>(),
    })
}

fn json_value(change: &PropertyChange) -> Option<Value> {
    Some(match change {
        PropertyChange::Volume(v) => json!(v.0),
        PropertyChange::Mute(v) => json!(v.0),
        PropertyChange::Bass(v) => json!(v.0),
        PropertyChange::Treble(v) => json!(v.0),
        PropertyChange::Loudness(v) => json!(v.0),
        PropertyChange::Balance(b) => {
            json!({"left": b.left, "right": b.right, "position": b.position()})
        }
        PropertyChange::OutputFixed(v) => json!(v.0),
        PropertyChange::Trueplay(v) => json!(v.0),
        PropertyChange::TrueplayAvailable(v) => json!(v.0),
        PropertyChange::SubEnabled(v) => json!(v.0),
        PropertyChange::SubLevel(v) => json!(v.0),
        PropertyChange::SurroundEnabled(v) => json!(v.0),
        PropertyChange::SurroundLevel(v) => json!(v.0),
        PropertyChange::MusicSurroundLevel(v) => json!(v.0),
        PropertyChange::SurroundMode(m) => json!(surround_mode(m)),
        PropertyChange::NightMode(v) => json!(v.0),
        PropertyChange::SpeechEnhancement(v) => json!(v.is_on()),
        PropertyChange::SpeechEnhanceEnabled(v) => json!(v.0),
        PropertyChange::AudioDelay(v) => json!(v.0),
        PropertyChange::HeightChannelLevel(v) => json!(v.0),
        PropertyChange::OpticalConnected(v) => json!(v.0),
        PropertyChange::IrRepeater(v) => json!(ir_repeater(v)),
        PropertyChange::LedFeedback(v) => json!(v.0),
        PropertyChange::LineInConnected(v) => json!(v.0),
        PropertyChange::LineInLevel(v) => json!({"left": v.left, "right": v.right}),
        PropertyChange::StatusLight(v) => json!(v.0),
        PropertyChange::ButtonLock(v) => json!(v.0),
        PropertyChange::MicEnabled(v) => json!(v.0),
        PropertyChange::Battery(b) => json!({
            "level": b.level,
            "charging": charging(&b.charging),
            "temperature_c": b.temperature_c,
        }),
        PropertyChange::RoomName(v) => json!(v.0),
        PropertyChange::SoftwareVersion(v) => json!(v.0),
        PropertyChange::BondedSet(b) => bonded_set_json(b),
        PropertyChange::PlaybackState(s) => json!(playback(s)),
        PropertyChange::Position(p) => {
            json!({"position_ms": p.position_ms, "duration_ms": p.duration_ms})
        }
        PropertyChange::CurrentTrack(t) => {
            track_json(&t.title, &t.artist, &t.album, &t.album_art_uri, &t.uri)
        }
        PropertyChange::NextTrack(t) => next_track_json(t),
        PropertyChange::MediaSource(m) => json!({
            "uri": m.uri,
            "title": m.title,
            "source": m.source().map(source_name),
        }),
        PropertyChange::QueuePosition(q) => json!({"track": q.track, "total": q.total}),
        PropertyChange::Queue(q) => queue_json(q),
        PropertyChange::PlayMode(m) => json!(play_mode(m)),
        PropertyChange::ValidPlayModes(m) => json!(m.iter().collect::<Vec<_>>()),
        PropertyChange::CrossfadeMode(v) => json!(v.0),
        PropertyChange::SleepTimer(t) => json!({"remaining_ms": t.remaining_ms}),
        PropertyChange::TransportActions(a) => json!(a.iter().collect::<Vec<_>>()),
        PropertyChange::TransportStatus(s) => json!(transport_status(s)),
        PropertyChange::AlarmRunning(v) => json!(v.0),
        PropertyChange::SnoozeRunning(v) => json!(v.0),
        PropertyChange::GroupName(v) => json!(v.0),
        PropertyChange::GroupVolume(v) => json!(v.0),
        PropertyChange::GroupMute(v) => json!(v.0),
        PropertyChange::GroupVolumeChangeable(v) => json!(v.0),
        PropertyChange::GroupMembership(m) => json!({
            "group_id": m.group_id.as_str(),
            "is_coordinator": m.is_coordinator,
        }),
        PropertyChange::Alarms(a) => alarms_json(a),
        PropertyChange::Favorites(f) => favorites_json(f),
        PropertyChange::Playlists(p) => playlists_json(p),
        PropertyChange::SoftwareUpdate(u) => update_json(u, None),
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
            household: false,
            behind: None,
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

    // --- properties added in sonos-sdk 0.15 ---------------------------------

    fn text_of(change: &PropertyChange) -> String {
        super::text(change).expect("has text")
    }

    fn json_of(change: &PropertyChange) -> Value {
        json_value(change).expect("has JSON")
    }

    /// Every key `watch` can show renders as text and as JSON; none falls
    /// through to the catch-all that drops it.
    #[test]
    fn every_watch_key_renders_as_text_and_json() {
        for change in super::super::track::tests::sample_changes() {
            let mut l = line(change.key(), &change, None, None);
            l.behind = Some(vec![]);
            assert!(human(&l, &style()).is_some(), "{}", change.key());
            assert!(json(&l).is_some(), "{}", change.key());
        }
    }

    #[test]
    fn speaker_switches_read_as_words() {
        use sonos_sdk::*;
        let cases = [
            (
                PropertyChange::OutputFixed(OutputFixed::new(true)),
                "fixed",
                json!(true),
            ),
            (
                PropertyChange::OutputFixed(OutputFixed::new(false)),
                "variable",
                json!(false),
            ),
            (
                PropertyChange::Trueplay(Trueplay::new(true)),
                "on",
                json!(true),
            ),
            (
                PropertyChange::TrueplayAvailable(TrueplayAvailable::new(false)),
                "unavailable",
                json!(false),
            ),
            (
                PropertyChange::SpeechEnhanceEnabled(SpeechEnhanceEnabled::new(true)),
                "on",
                json!(true),
            ),
            (
                PropertyChange::OpticalConnected(OpticalConnected::new(true)),
                "connected",
                json!(true),
            ),
            (
                PropertyChange::IrRepeater(IrRepeater::Disabled),
                "disabled",
                json!("disabled"),
            ),
            (
                PropertyChange::IrRepeater(IrRepeater::On),
                "on",
                json!("on"),
            ),
            (
                PropertyChange::LedFeedback(LedFeedback::new(false)),
                "off",
                json!(false),
            ),
            (
                PropertyChange::LineInConnected(LineInConnected::new(false)),
                "disconnected",
                json!(false),
            ),
            (
                PropertyChange::StatusLight(StatusLight::new(true)),
                "on",
                json!(true),
            ),
            (
                PropertyChange::ButtonLock(ButtonLock::new(true)),
                "locked",
                json!(true),
            ),
            (
                PropertyChange::MicEnabled(MicEnabled::new(false)),
                "off",
                json!(false),
            ),
            (
                PropertyChange::RoomName(RoomName::new("Den")),
                "Den",
                json!("Den"),
            ),
            (
                PropertyChange::SoftwareVersion(SoftwareVersion::new("85.0-64200")),
                "85.0-64200",
                json!("85.0-64200"),
            ),
            (
                PropertyChange::AlarmRunning(AlarmRunning::new(true)),
                "running",
                json!(true),
            ),
            (
                PropertyChange::SnoozeRunning(SnoozeRunning::new(true)),
                "snoozing",
                json!(true),
            ),
            (
                PropertyChange::GroupName(GroupName::new("Living Room + 1")),
                "Living Room + 1",
                json!("Living Room + 1"),
            ),
        ];
        for (change, text, value) in cases {
            assert_eq!(text_of(&change), text, "{}", change.key());
            assert_eq!(json_of(&change), value, "{}", change.key());
        }
    }

    #[test]
    fn levels_show_previous_and_new() {
        use sonos_sdk::{Balance, HeightChannelLevel, LineInLevel};
        let new = PropertyChange::HeightChannelLevel(HeightChannelLevel::new(-2));
        let old = PropertyChange::HeightChannelLevel(HeightChannelLevel::new(3));
        assert!(body(&line("height_channel_level", &new, Some(&old), None)).ends_with("+3 → -2"));
        assert_eq!(json_of(&new), json!(-2));

        let new = PropertyChange::Balance(Balance::new(80, 100));
        let old = PropertyChange::Balance(Balance::CENTER);
        assert!(body(&line("balance", &new, Some(&old), None)).ends_with("center → right 20"));
        assert_eq!(
            text_of(&PropertyChange::Balance(Balance::new(100, 0))),
            "left 100"
        );
        assert_eq!(
            json_of(&new),
            json!({"left": 80, "right": 100, "position": 20})
        );

        let new = PropertyChange::LineInLevel(LineInLevel::new(4, 4));
        let old = PropertyChange::LineInLevel(LineInLevel::new(1, 1));
        assert!(body(&line("line_in_level", &new, Some(&old), None)).ends_with("1 → 4"));
        assert_eq!(
            text_of(&PropertyChange::LineInLevel(LineInLevel::new(4, 6))),
            "4/6"
        );
        assert_eq!(json_of(&new), json!({"left": 4, "right": 4}));
    }

    #[test]
    fn battery_shows_level_and_charging() {
        use sonos_sdk::{Battery, ChargingState};
        let b = PropertyChange::Battery(Battery::new(85, ChargingState::Charging, Some(35)));
        assert_eq!(text_of(&b), "85%, charging");
        assert_eq!(
            json_of(&b),
            json!({"level": 85, "charging": "charging", "temperature_c": 35})
        );
        let b = PropertyChange::Battery(Battery::new(40, ChargingState::Unknown, None));
        assert_eq!(text_of(&b), "40%");
        assert_eq!(json_of(&b)["charging"], "unknown");
        assert!(json_of(&b)["temperature_c"].is_null());
    }

    #[test]
    fn bonded_set_names_the_kind_and_roles() {
        use sonos_sdk::{BondedSet, SpeakerId};
        assert_eq!(
            text_of(&PropertyChange::BondedSet(BondedSet::standalone())),
            "standalone"
        );
        let ht =
            BondedSet::from_channel_maps("RINCON_A:LF,RF;RINCON_B:LR;RINCON_C:RR;RINCON_D:SW", "");
        let change = PropertyChange::BondedSet(ht);
        assert_eq!(
            text_of(&change),
            "home theater: main, left surround, right surround, sub"
        );
        let v = json_of(&change);
        assert_eq!(v["kind"], "home_theater");
        assert_eq!(
            v["members"][1],
            json!({"id": "RINCON_B", "channels": "LR", "role": "left_surround"})
        );
        let pair = BondedSet::from_channel_maps("", "RINCON_A:LF,LF;RINCON_B:RF,RF");
        assert_eq!(
            pair.role_of(&SpeakerId::new("RINCON_B"))
                .map(|r| r.label().to_string()),
            Some("Right".into())
        );
        assert_eq!(
            text_of(&PropertyChange::BondedSet(pair)),
            "stereo pair: left, right"
        );
    }

    #[test]
    fn playback_extras_read_as_the_app_says() {
        use sonos_sdk::*;
        let next = PropertyChange::NextTrack(
            NextTrack::new()
                .with_title("House of Cards")
                .with_artist("Radiohead"),
        );
        assert_eq!(text_of(&next), "Radiohead - House of Cards");
        assert_eq!(json_of(&next)["title"], "House of Cards");
        assert!(json_of(&next)["uri"].is_null());
        assert_eq!(
            text_of(&PropertyChange::NextTrack(NextTrack::new())),
            "none"
        );

        let station = MediaSource::new("x-sonosapi-stream:s1?sid=254").with_title("KEXP");
        let change = PropertyChange::MediaSource(station);
        assert_eq!(text_of(&change), "KEXP");
        assert_eq!(
            json_of(&change),
            json!({"uri": "x-sonosapi-stream:s1?sid=254", "title": "KEXP", "source": "stream"})
        );
        let queue = PropertyChange::MediaSource(MediaSource::new("x-rincon-queue:RINCON_A#0"));
        assert_eq!(text_of(&queue), "queue");
        let tv = PropertyChange::MediaSource(MediaSource::new("x-sonos-htastream:RINCON_A:spdif"));
        assert_eq!(text_of(&tv), "tv");
        let nothing = PropertyChange::MediaSource(MediaSource::new(""));
        assert_eq!(text_of(&nothing), "nothing loaded");
        assert!(json_of(&nothing)["source"].is_null());

        let at = PropertyChange::QueuePosition(QueuePosition::new(3, 12));
        assert_eq!(text_of(&at), "track 3 of 12");
        assert_eq!(json_of(&at), json!({"track": 3, "total": 12}));
        assert_eq!(
            text_of(&PropertyChange::QueuePosition(QueuePosition::new(0, 0))),
            "empty"
        );

        let modes = PropertyChange::ValidPlayModes(ValidPlayModes::from_upnp("SHUFFLE,REPEAT"));
        assert_eq!(text_of(&modes), "SHUFFLE, REPEAT");
        assert_eq!(json_of(&modes), json!(["SHUFFLE", "REPEAT"]));
        let none = PropertyChange::ValidPlayModes(ValidPlayModes::from_upnp(""));
        assert_eq!(text_of(&none), "none");
        assert_eq!(json_of(&none), json!([]));

        let actions =
            PropertyChange::TransportActions(TransportActions::from_upnp("Set, Stop, Pause, Play"));
        assert_eq!(text_of(&actions), "Set, Stop, Pause, Play");
        assert_eq!(json_of(&actions), json!(["Set", "Stop", "Pause", "Play"]));

        let status = PropertyChange::TransportStatus(TransportStatus::ErrorOccurred);
        assert_eq!(text_of(&status), "error_occurred");
        assert_eq!(json_of(&status), json!("error_occurred"));
        let odd = PropertyChange::TransportStatus(TransportStatus::from_upnp("BUSY"));
        assert_eq!(text_of(&odd), "BUSY");
    }

    #[test]
    fn the_queue_is_counted_in_text_and_whole_in_json() {
        use sonos_sdk::{Queue, QueueItem};
        let mut first = QueueItem::new(1);
        first.title = Some("Reckoner".into());
        let queue = PropertyChange::Queue(Queue::new(vec![first, QueueItem::new(2)], 7));
        assert_eq!(text_of(&queue), "2 tracks");
        let v = json_of(&queue);
        assert_eq!(v["update_id"], 7);
        assert_eq!(v["tracks"].as_array().unwrap().len(), 2);
        assert_eq!(v["tracks"][0]["title"], "Reckoner");
        assert_eq!(v["tracks"][1]["position"], 2);
        assert_eq!(
            text_of(&PropertyChange::Queue(Queue::new(
                vec![QueueItem::new(1)],
                1
            ))),
            "1 track"
        );
        assert_eq!(text_of(&PropertyChange::Queue(Queue::default())), "empty");
    }

    fn alarm(id: u32, enabled: bool) -> sonos_sdk::Alarm {
        let mut a = sonos_sdk::Alarm::new(id, sonos_sdk::SpeakerId::new("RINCON_A"));
        a.start_time = "07:00:00".into();
        a.enabled = enabled;
        a.volume = 20;
        a.recurrence = sonos_sdk::Recurrence::Weekdays;
        a.program_metadata = "<DIDL-Lite/>".into();
        a
    }

    #[test]
    fn alarms_are_summarised_in_text_and_listed_in_json() {
        use sonos_sdk::Alarms;
        let list = PropertyChange::Alarms(Alarms::new(vec![
            alarm(1, true),
            alarm(2, true),
            alarm(3, false),
        ]));
        assert_eq!(text_of(&list), "3 alarms (2 enabled)");
        let v = json_of(&list);
        assert_eq!(v.as_array().unwrap().len(), 3);
        assert_eq!(
            v[0],
            json!({
                "id": 1,
                "start_time": "07:00:00",
                "duration": "",
                "recurrence": "WEEKDAYS",
                "enabled": true,
                "room": "RINCON_A",
                "program_uri": "",
                "play_mode": null,
                "volume": 20,
                "include_linked_zones": false,
            })
        );
        assert_eq!(
            text_of(&PropertyChange::Alarms(Alarms::new(vec![alarm(1, false)]))),
            "1 alarm (0 enabled)"
        );
        assert_eq!(
            text_of(&PropertyChange::Alarms(Alarms::default())),
            "no alarms"
        );
    }

    #[test]
    fn favorites_and_playlists_are_counted_in_text_and_listed_in_json() {
        use sonos_sdk::{Favorite, FavoriteKind, Favorites, Playlist, Playlists};
        let mut jazz = Favorite::new("FV:2/1", "Morning Jazz");
        jazz.kind = Some(FavoriteKind::InstantPlay);
        let favorites: Vec<Favorite> = (0..12)
            .map(|i| Favorite::new(format!("FV:2/{i}"), format!("F{i}")))
            .chain([jazz])
            .collect();
        let change = PropertyChange::Favorites(Favorites::new(favorites));
        assert_eq!(text_of(&change), "13 favorites");
        let v = json_of(&change);
        assert_eq!(v.as_array().unwrap().len(), 13);
        assert_eq!(
            v[12],
            json!({"id": "FV:2/1", "title": "Morning Jazz", "uri": null, "album_art_uri": null, "description": null, "kind": "instant_play"})
        );
        assert_eq!(
            text_of(&PropertyChange::Favorites(Favorites::default())),
            "no favorites"
        );

        let road = Playlist::new("SQ:0", "Road Trip");
        let change = PropertyChange::Playlists(Playlists::new(vec![road]));
        assert_eq!(text_of(&change), "1 playlist");
        assert_eq!(
            json_of(&change),
            json!([{"id": "SQ:0", "title": "Road Trip", "uri": null, "album_art_uri": null}])
        );
        assert_eq!(
            text_of(&PropertyChange::Playlists(Playlists::default())),
            "no playlists"
        );
    }

    /// Titles, names and statuses come from the speakers, so none may carry
    /// an escape sequence or a line break into the terminal.
    #[test]
    fn speaker_text_reaches_the_terminal_on_one_line_without_escapes() {
        use sonos_sdk::{GroupName, MediaSource, RoomName, TransportStatus};
        let hostile = "a\x1b]0;owned\x07b\nc\rd\u{9b}2Je";
        for change in [
            PropertyChange::MediaSource(
                MediaSource::new("x-rincon-mp3radio:1").with_title(hostile),
            ),
            PropertyChange::RoomName(RoomName::new(hostile)),
            PropertyChange::GroupName(GroupName::new(hostile)),
            PropertyChange::TransportStatus(TransportStatus::from_upnp(hostile)),
        ] {
            let mut l = line(change.key(), &change, None, None);
            l.speaker.name = hostile.to_string();
            let text = human(&l, &style()).expect("renders");
            assert!(!text.chars().any(char::is_control), "{text:?}");
            assert!(text.contains("a ]0;owned b c d 2Je"), "{text:?}");
        }
    }

    fn household_line<'a>(value: &'a PropertyChange, behind: Option<Vec<Who>>) -> Line<'a> {
        let mut l = line(value.key(), value, None, None);
        l.household = true;
        l.behind = behind;
        l
    }

    #[test]
    fn household_lines_name_the_household_not_a_speaker() {
        let alarms = PropertyChange::Alarms(sonos_sdk::Alarms::new(vec![alarm(1, true)]));
        let l = household_line(&alarms, None);
        assert_eq!(
            body(&l),
            "household       alarms            1 alarm (1 enabled)"
        );
        let v = parsed(&l);
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["v", "time", "type", "household", "value", "previous"]
        );
        assert_eq!(
            v["household"],
            json!({"via": {"id": "RINCON_A", "name": "Living Room"}})
        );
        assert_eq!(v["type"], "alarms");
    }

    #[test]
    fn software_update_says_who_is_behind() {
        use sonos_sdk::{SoftwareUpdate, UpdateItem};
        let offered =
            PropertyChange::SoftwareUpdate(SoftwareUpdate::new(UpdateItem::new("98.1-83231")));
        let kitchen = Who {
            id: "RINCON_K".into(),
            name: "Kitchen".into(),
        };

        let l = household_line(&offered, Some(vec![kitchen.clone()]));
        assert!(
            body(&l).ends_with("software_update   update 98.1-83231 available, 1 speaker behind"),
            "{}",
            body(&l)
        );
        let v = parsed(&l);
        assert_eq!(
            v["value"],
            json!({
                "available": {"version": "98.1-83231", "kind": "Software", "url": null},
                "behind": [{"id": "RINCON_K", "name": "Kitchen"}],
            })
        );

        let l = household_line(&offered, Some(vec![kitchen.clone(), living_room()]));
        assert!(body(&l).ends_with("available, 2 speakers behind"));
        let l = household_line(&offered, Some(vec![]));
        assert!(body(&l).ends_with("98.1-83231, every speaker has it"));
        let l = household_line(&offered, None);
        assert!(body(&l).ends_with("update 98.1-83231 available"));
        assert!(parsed(&l)["value"]["behind"].is_null());

        let none = PropertyChange::SoftwareUpdate(SoftwareUpdate::none());
        let mut l = household_line(&none, Some(vec![]));
        l.previous = Some(&offered);
        assert!(body(&l).ends_with("no update"));
        let v = parsed(&l);
        assert_eq!(v["value"], json!({"available": null, "behind": []}));
        assert_eq!(v["previous"]["available"]["version"], "98.1-83231");
        assert!(v["previous"]["behind"].is_null());
    }
}
