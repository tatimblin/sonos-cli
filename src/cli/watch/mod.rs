//! `sonos watch`: stream state changes, one line each, until Ctrl-C.
//!
//! Unlike every other command this never returns a single output string, so
//! `main` runs it directly instead of through `run_command`.

mod render;
mod subscribe;
mod track;

use std::collections::{HashMap, HashSet};
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Utc};
use sonos_sdk::{
    ChangeEvent, CurrentTrack, DiagnosticsHandle, GroupId, PlaybackSource, PropertyChange,
    RawVariable, SoftwareUpdate, SoftwareVersion, SonosSystem, SpeakerId,
};

use clap::ValueEnum;

use crate::cli::{find_group, find_speaker, GlobalFlags, WatchKey};
use crate::config::Config;
use crate::errors::CliError;

use render::{GroupRef, Line, Membership, Style, Who};
use subscribe::WatchSet;
use track::{household, DiagScope, Filter, Level, Tracker, Verdict};

/// How long after a watch starts its first value counts as the startup
/// baseline rather than a change.
const SETTLE: Duration = Duration::from_secs(3);

/// How long to wait for an event before doing idle work (re-syncing watches
/// after a regroup, the startup checks).
const IDLE: Duration = Duration::from_millis(250);

/// The longest an event is held before printing. Events are held until the
/// stream goes quiet, because one change arrives as several events whose order
/// is not settled: a speaker joining a group reports its new transport before
/// the topology that says it is now a member.
const HOLD: Duration = Duration::from_secs(1);

/// The parsed `watch` arguments.
#[derive(Debug, Clone, Default)]
pub struct WatchArgs {
    pub json: bool,
    pub initial: bool,
    pub properties: Vec<WatchKey>,
    /// Also print the raw variables of every NOTIFY the watches receive.
    pub diagnostics: bool,
}

/// Run `sonos watch` until interrupted, or until stdout closes.
pub fn run(
    system: &SonosSystem,
    config: &Config,
    global: &GlobalFlags,
    args: &WatchArgs,
) -> ExitCode {
    // Subscribe to changes before any watch starts, so none is missed.
    let changes = system.iter();
    let color = !args.json && io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let mut watcher = match Watcher::new(system, config, global, args, SETTLE, color) {
        Ok(w) => w,
        Err(e) => {
            tracing::debug!("{e:?}");
            eprintln!("error: {e}");
            if let Some(hint) = e.recovery_hint() {
                eprintln!("{hint}");
            }
            return e.exit_code();
        }
    };

    let mut out = io::stdout().lock();
    loop {
        let written = match changes.recv_timeout(IDLE) {
            Some(event) => watcher.push(event, &mut out),
            None => match watcher.flush(&mut out) {
                Ok(()) => match watcher.idle(Instant::now()) {
                    Some(code) => return code,
                    None => Ok(()),
                },
                Err(e) => Err(e),
            },
        };
        if let Err(e) = written {
            return write_failed(&e);
        }
    }
}

/// Whether `speaker` is playing whatever another speaker plays.
fn follows_another(change: &PropertyChange, system: &SonosSystem, speaker: &SpeakerId) -> bool {
    let track = match change {
        PropertyChange::CurrentTrack(track) => Some(track.clone()),
        _ => system.state_manager().get_property::<CurrentTrack>(speaker),
    };
    track.and_then(|t| t.source()) == Some(PlaybackSource::GroupFollower)
}

/// A closed pipe (`sonos watch | head`) is a normal way to stop.
fn write_failed(e: &io::Error) -> ExitCode {
    if e.kind() == io::ErrorKind::BrokenPipe {
        return ExitCode::SUCCESS;
    }
    eprintln!("error: cannot write output: {e}");
    ExitCode::from(1)
}

/// The state of one `watch` run.
pub struct Watcher<'a> {
    system: &'a SonosSystem,
    /// Properties held, which always include `group_membership`: re-syncing
    /// after a regroup depends on it.
    watched: HashSet<WatchKey>,
    /// Properties printed: what the user asked for.
    shown: HashSet<&'static str>,
    watches: WatchSet,
    /// One diagnostics handle per speaker when `--diagnostics` is on. They
    /// open no subscription: they report the NOTIFYs `watches` already
    /// receives, so both are held for the whole run.
    diagnostics: Option<HashMap<SpeakerId, DiagnosticsHandle>>,
    tracker: Tracker,
    filter: Filter,
    json: bool,
    style: Style,
    require_live: bool,
    names: HashMap<SpeakerId, String>,
    /// Coordinator name of every group seen, kept after the group is gone so a
    /// speaker that leaves can still say which group it left.
    group_names: HashMap<GroupId, String>,
    started: Instant,
    settle: Duration,
    checked: bool,
    dirty: bool,
    /// Events received but not yet printed; see [`HOLD`].
    pending: Vec<ChangeEvent>,
}

impl<'a> Watcher<'a> {
    pub fn new(
        system: &'a SonosSystem,
        config: &Config,
        global: &GlobalFlags,
        args: &WatchArgs,
        settle: Duration,
        color: bool,
    ) -> Result<Self, CliError> {
        if global.offline {
            return Err(CliError::Validation(
                "watch needs live speakers; --offline does not apply".into(),
            ));
        }
        if global.quiet {
            return Err(CliError::Validation(
                "--quiet would hide everything watch prints".into(),
            ));
        }
        let speakers = system.speakers();
        if speakers.is_empty() {
            return Err(CliError::SpeakerNotFound("no speakers available".into()));
        }

        // --group wins over --speaker, as everywhere else.
        let filter = if let Some(name) = &global.group {
            Filter::Group(find_group(system, config.resolve_alias(name))?.coordinator_id())
        } else if let Some(name) = &global.speaker {
            Filter::Speaker(find_speaker(system, config.resolve_alias(name))?.id)
        } else {
            Filter::All
        };

        // Everything by default: flags narrow what is shown, and reveal only
        // what is too large to stream (see `WatchKey::is_default`).
        let selected = if args.properties.is_empty() {
            WatchKey::value_variants()
                .iter()
                .copied()
                .filter(|k| k.is_default())
                .collect()
        } else {
            args.properties.clone()
        };
        let shown: HashSet<&'static str> = selected.iter().map(|k| k.key()).collect();
        let mut watched: HashSet<WatchKey> = selected.into_iter().collect();
        watched.insert(WatchKey::GroupMembership);

        let names: HashMap<SpeakerId, String> =
            speakers.into_iter().map(|s| (s.id, s.name)).collect();
        let style = Style {
            // Room for a group's " +N" suffix, and for the household label.
            name_width: names
                .values()
                .map(|n| n.chars().count() + 3)
                .chain([render::HOUSEHOLD_LABEL.len()])
                .max()
                .unwrap_or(0),
            // Every key is at least as wide as `diag`.
            key_width: shown.iter().map(|k| k.len()).max().unwrap_or(0),
            color,
        };

        let now = Instant::now();
        let mut watcher = Self {
            system,
            watched,
            shown,
            watches: WatchSet::default(),
            diagnostics: args.diagnostics.then(HashMap::new),
            tracker: Tracker::new(settle, args.initial, !args.json),
            filter,
            json: args.json,
            style,
            require_live: global.require_live,
            names,
            group_names: HashMap::new(),
            started: now,
            settle,
            checked: false,
            dirty: false,
            pending: Vec::new(),
        };
        watcher.sync(now);
        Ok(watcher)
    }

    fn sync(&mut self, now: Instant) {
        for group in self.system.groups() {
            if let Some(name) = self.names.get(&group.coordinator_id()) {
                self.group_names.insert(group.id.clone(), name.clone());
            }
        }
        // Diagnostics first, so the first NOTIFY of each new subscription,
        // which carries every variable, is read for them.
        if let Some(held) = &mut self.diagnostics {
            for speaker in self.system.speakers() {
                if !held.contains_key(&speaker.id) {
                    held.insert(speaker.id.clone(), speaker.watch_diagnostics());
                }
            }
        }
        for (id, key) in self.watches.sync(self.system, &self.watched) {
            self.tracker.arm(id, key.key(), now);
        }
    }

    /// Hold `event` until the stream goes quiet, or print what is held once the
    /// oldest event has waited [`HOLD`].
    pub fn push(&mut self, event: ChangeEvent, out: &mut impl Write) -> io::Result<()> {
        self.pending.push(event);
        if self.pending[0].timestamp.elapsed() >= HOLD {
            self.flush(out)?;
        }
        Ok(())
    }

    /// Print every held event, judged against the state as it is now.
    pub fn flush(&mut self, out: &mut impl Write) -> io::Result<()> {
        for event in std::mem::take(&mut self.pending) {
            self.handle(&event, out)?;
        }
        Ok(())
    }

    /// Print `event` if it is one the user asked for.
    fn handle(&mut self, event: &ChangeEvent, out: &mut impl Write) -> io::Result<()> {
        let change = &event.change;
        if matches!(change, PropertyChange::GroupMembership(_)) {
            self.dirty = true;
        }
        // Raw variables skip the property rules below: they are not in `-p`,
        // and a member's own NOTIFYs are reported as it sent them.
        if let PropertyChange::Diagnostic(raw) = change {
            return self.handle_diagnostic(event, raw, out);
        }
        if !self.shown.contains(change.key()) {
            return Ok(());
        }

        let state = self.system.state_manager();
        let level = Level::of_change(change);
        let group = state.get_group_for_speaker(&event.speaker_id);
        // A playback change also reaches members that watch it; it is printed
        // once, from the coordinator.
        if level == Level::Coordinator
            && group
                .as_ref()
                .is_some_and(|g| g.coordinator_id != event.speaker_id)
        {
            return Ok(());
        }
        // A speaker that follows a coordinator still reports its own transport,
        // as `playing` an `x-rincon:` track. That is noise even before the
        // topology catches up to say it joined.
        if level == Level::Coordinator && follows_another(change, self.system, &event.speaker_id) {
            return Ok(());
        }
        // A household value is the same whichever speaker reports it, so it
        // is remembered once and a repeat through another speaker is skipped.
        let owner = match level {
            Level::System => household(),
            _ => event.speaker_id.clone(),
        };
        // Every value is remembered, printed or not, so the next line that does
        // print shows the true previous value.
        let previous = match self.tracker.observe(&owner, change, event.timestamp) {
            Verdict::Print(previous) => previous,
            Verdict::Baseline | Verdict::Skip => return Ok(()),
        };
        // A speaker alone in its group reports every volume or mute change twice,
        // as its own and as the group's. The text keeps one; JSON keeps both for
        // programs that track the group's value.
        if !self.json
            && level == Level::Group
            && group.as_ref().is_some_and(|g| g.member_ids.len() <= 1)
        {
            return Ok(());
        }
        let coordinator_of =
            |id: &SpeakerId| state.get_group_for_speaker(id).map(|g| g.coordinator_id);
        if !self
            .filter
            .matches(&event.speaker_id, level, coordinator_of)
        {
            return Ok(());
        }

        let line = Line {
            time: wall_time(event.timestamp),
            key: change.key(),
            speaker: Who {
                id: event.speaker_id.as_str().to_string(),
                name: self.name(&event.speaker_id),
            },
            household: level == Level::System,
            group: match level {
                Level::Speaker | Level::System => None,
                Level::Coordinator | Level::Group => group.map(|g| GroupRef {
                    id: g.id.as_str().to_string(),
                    name: self.name(&g.coordinator_id),
                    others: g.member_ids.len().saturating_sub(1),
                }),
            },
            value: change,
            previous: previous.as_ref(),
            membership: match (change, &previous) {
                (PropertyChange::GroupMembership(now), before) => Some((
                    self.membership(&now.group_id, now.is_coordinator),
                    match before {
                        Some(PropertyChange::GroupMembership(b)) => {
                            Some(self.membership(&b.group_id, b.is_coordinator))
                        }
                        _ => None,
                    },
                )),
                _ => None,
            },
            behind: match change {
                PropertyChange::SoftwareUpdate(update) => self.behind(update),
                _ => None,
            },
        };

        let text = if self.json {
            render::json(&line)
        } else {
            render::human(&line, &self.style)
        };
        match text {
            Some(text) => writeln!(out, "{text}"),
            None => Ok(()),
        }
    }

    /// Print a raw variable if diagnostics are on and the filter lets it
    /// through.
    ///
    /// No dedupe here: the SDK reports a variable only when its value differs
    /// from the last one that speaker sent, so a NOTIFY repeating the same
    /// values prints nothing.
    fn handle_diagnostic(
        &mut self,
        event: &ChangeEvent,
        raw: &RawVariable,
        out: &mut impl Write,
    ) -> io::Result<()> {
        if self.diagnostics.is_none() {
            return Ok(());
        }
        if !self.tracker.observe_diagnostic(&event.speaker_id, raw) {
            return Ok(());
        }
        let state = self.system.state_manager();
        let scope = DiagScope::of(raw);
        let coordinator_of =
            |id: &SpeakerId| state.get_group_for_speaker(id).map(|g| g.coordinator_id);
        if !scope.passes(&self.filter, &event.speaker_id, coordinator_of) {
            return Ok(());
        }
        // A group's variable from its coordinator is labelled with the group,
        // like the group's properties.
        let group = match scope {
            DiagScope::Group(_) => state
                .get_group_for_speaker(&event.speaker_id)
                .filter(|g| g.coordinator_id == event.speaker_id)
                .map(|g| GroupRef {
                    id: g.id.as_str().to_string(),
                    name: self.name(&g.coordinator_id),
                    others: g.member_ids.len().saturating_sub(1),
                }),
            DiagScope::Speaker(_) => None,
        };
        let line = Line {
            time: wall_time(event.timestamp),
            key: RawVariable::KEY,
            speaker: Who {
                id: event.speaker_id.as_str().to_string(),
                name: self.name(&event.speaker_id),
            },
            household: false,
            group,
            value: &event.change,
            previous: None,
            membership: None,
            behind: None,
        };
        let text = if self.json {
            render::json(&line)
        } else {
            render::human(&line, &self.style)
        };
        match text {
            Some(text) => writeln!(out, "{text}"),
            None => Ok(()),
        }
    }

    /// Work done while no events arrive. Returns an exit code when the run
    /// must end.
    pub fn idle(&mut self, now: Instant) -> Option<ExitCode> {
        if self.dirty {
            self.dirty = false;
            self.sync(now);
        }
        if !self.checked && now.saturating_duration_since(self.started) >= self.settle {
            self.checked = true;
            if !self.tracker.seen_any() {
                if self.require_live {
                    eprintln!("error: no speaker reported any state");
                    eprintln!("Check that your speakers are on the same network, then retry.");
                    return Some(ExitCode::from(1));
                }
                eprintln!("warning: no speaker has reported state yet; still watching");
            }
            if self.watches.polling() {
                eprintln!(
                    "note: events are not reaching this machine; polling instead, so changes may show a few seconds late"
                );
            }
        }
        None
    }

    fn name(&self, id: &SpeakerId) -> String {
        self.names
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.as_str().to_string())
    }

    /// The speakers running an older version than `update` offers, or `None`
    /// when no speaker's version is known yet.
    fn behind(&self, update: &SoftwareUpdate) -> Option<Vec<Who>> {
        let state = self.system.state_manager();
        let mut known = false;
        let mut behind: Vec<Who> = self
            .system
            .speakers()
            .into_iter()
            .filter_map(|s| {
                let version = state.get_property::<SoftwareVersion>(&s.id)?;
                known = true;
                update.is_newer_than(&version).then(|| Who {
                    id: s.id.as_str().to_string(),
                    name: s.name,
                })
            })
            .collect();
        behind.sort_by(|a, b| a.name.cmp(&b.name));
        known.then_some(behind)
    }

    fn membership(&self, group_id: &GroupId, is_coordinator: bool) -> Membership {
        let info = self.system.state_manager().get_group(group_id);
        let group_name = info
            .as_ref()
            .map(|g| self.name(&g.coordinator_id))
            .or_else(|| self.group_names.get(group_id).cloned())
            .unwrap_or_else(|| group_id.as_str().to_string());
        Membership {
            group_id: group_id.as_str().to_string(),
            group_name,
            is_coordinator,
            others: info.map_or(0, |g| g.member_ids.len().saturating_sub(1)),
        }
    }
}

/// When the change was observed, on the wall clock. `ChangeEvent` carries a
/// monotonic `Instant`, which has no calendar time of its own.
fn wall_time(observed: Instant) -> DateTime<Utc> {
    DateTime::<Utc>::from(SystemTime::now() - observed.elapsed())
}

#[cfg(test)]
mod tests;
