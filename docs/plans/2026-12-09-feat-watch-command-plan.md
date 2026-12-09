---
title: "feat: sonos watch, a streaming change log"
type: feat
status: completed
date: 2026-12-09
milestone: "Milestone 11: Watch (docs/product/roadmap.md)"
---

# Feat: `sonos watch`

## Context

The next feature after cleanup. `sonos watch` streams Sonos state changes until Ctrl-C: one plain line per change for people, and `--json` (NDJSON) for tools like jq, Vector, Fluent Bit, Loki, Telegraf, Node-RED, or an MQTT bridge (`| mosquitto_pub -l`) into Home Assistant. It needs no SDK changes: the change stream (`SonosSystem::iter()`) and per-property watches exist, and the event path was just hardened (roadmap items 8–9).

**Format research outcome**
- **No OpenTelemetry.** OTLP/JSON is a collector-to-collector transport: deeply nested and unreadable on stdout. People who want OTel can point the collector's `filelog` receiver at the NDJSON.
- **No CloudEvents either.** It is built for message brokers and webhooks. We keep its field names (`type`, `time`) so a `--format cloudevents` option could be added later.
- **Precedent:** `docker events` and `journalctl -f` put the timestamp first, then who changed and what. JSON is opt-in. clig.dev recommends `--json`.
- **Sonos tools** (node-sonos-http-api, SoCo) name events by type plus the speaker's id and room name, with old and new values.

**User decisions**
- By default, print changes only. Startup values are a silent baseline, and `--initial` prints them.
- Show every property by default. `-p` only narrows the set. (Revised after review: an earlier draft hid `position`, `sleep_timer` and `group_volume_changeable`; flags should narrow, never reveal.)

## Output

The human format looks like this:
- The time is local `HH:MM:SS`. Then the name, padded. A trailing `+N` means the group has N other members.
- Next comes the SDK property key: the same name in human and JSON output.
- Then the value, as `prev → new` when the previous value is known.
- Only the time is dimmed, and only when stdout is a TTY and `NO_COLOR` is unset.
```
14:03:22  Living Room     volume            32 → 35
14:03:25  Living Room +1  playback_state    playing
14:03:25  Living Room +1  current_track     Radiohead - Reckoner
14:03:31  Living Room +1  group_volume      30 → 28
14:03:40  Kitchen         group_membership  joined Living Room
```
How each kind of value is written:
- `mute`: `muted` / `unmuted`.
- On/off switches: `on` / `off`.
- `bass` and `treble`: signed, e.g. `+2 → -1`.
- `play_mode`: the CLI's existing names, e.g. `shuffle-no-repeat`.
- `group_membership`: `joined X`, `left X` or `standalone`.
- The human format skips `transitioning` and doesn't store it as the previous value, and a value equal to the last one is skipped, so a track change shows only the new `current_track`.

**`--json`** prints NDJSON: one compact object per line, versioned with `"v":1`:
- `time` is RFC 3339 UTC with milliseconds.
- `previous` is always present, and `null` when unknown.
- A `group` object is present only on coordinator-owned or group-scoped events. On those, `speaker` is the coordinator.
- Enum values are lowercase snake_case.
```
{"v":1,"time":"2026-12-09T22:03:22.481Z","type":"volume","speaker":{"id":"RINCON_A","name":"Living Room"},"value":35,"previous":32}
{"v":1,"time":"…","type":"playback_state","speaker":{"id":"RINCON_A","name":"Living Room"},"group":{"id":"RINCON_A:12","name":"Living Room"},"value":"playing","previous":"paused"}
{"v":1,"time":"…","type":"current_track","speaker":{…},"group":{…},"value":{"title":"Reckoner","artist":"Radiohead","album":"In Rainbows","album_art_uri":null,"uri":"x-sonos…"},"previous":null}
{"v":1,"time":"…","type":"group_membership","speaker":{"id":"RINCON_K","name":"Kitchen"},"value":{"group_id":"RINCON_A:13","group_name":"Living Room","is_coordinator":false},"previous":{…}}
```

## Flags

`sonos watch [--json] [--initial] [-p KEY]...` plus the existing global flags `-s/--speaker` and `-g/--group`.
- **No `-s`/`-g`:** watch all speakers. This differs from other commands, which pick a default group.
- **`-g G`:** the group's coordinator and its group events.
- **`-s S`:** S's own properties, plus playback and group events for S's current group.
- **Both given:** `-g` wins, following `resolve_target` (`src/cli/resolve.rs:28`).
- **Filters re-evaluate as topology changes.** Aliases resolve as usual.
- **`-p KEY`** (repeatable) narrows the output to those properties. Keys are validated, and shell completion offers them.
- **Default set:** every property. `position` shows where playback paused or a track started; `sleep_timer` appears only when something reads the timer, since speakers do not announce it.
- **Flag conflicts** give a validation error, exit 2:
  - `--offline`, because watch needs live speakers;
  - `--quiet`, because it would print nothing.
- **`--require-live`:** exit 1 if no speaker has reported anything by the end of the settle window. Without it, warn once on stderr and keep watching.

## Design (facts verified in code)

- **The store starts empty.** `watch()` does no I/O (`sonos-sdk/src/property/handles.rs:442`). The first NOTIFY for each property therefore arrives as a None → value event, and every value is part of a burst at startup.
  - **Settle window:** each (speaker, key) pair is armed when it is watched. The first value within 3 s is a silent baseline.
  - A first value after the window prints with `previous: null`, so a real change is never swallowed.
  - Keys a speaker never sends never get a baseline, for example home-theater keys on a non-home-theater speaker.
- **Duplicates.** A coordinator-owned change (playback, track) goes out under the coordinator. It then goes out again for every member watching it (`sonos-state/src/event_worker.rs:505-527`). Local writes go out under both (`state.rs:1002-1007`).
  - Watch transport keys on coordinators only.
  - Also print an event only if its speaker is the current coordinator.
- **Topology.** Member watches are never moved to the new coordinator after a regroup (`state.rs:1202` resolves the target once), and `Group` handles go stale.
  - On any `group_membership` event, mark the watch set dirty.
  - On the next idle (`recv_timeout(250ms)` returns `None`), re-enumerate `system.groups()`.
  - Acquire the new handles before dropping the old ones, so shared subscriptions survive thanks to ref-counting and the 50 ms grace period.
  - Before rebuilding, save the `group_id → name` map so `left X` can still name the old group.
- **Ordering.** Call `system.iter()` before any `watch()` call, so no event is missed.
- **Output plumbing.** Use `writeln!` to a `LineWriter` over stdout, so each line reaches `| jq` immediately.
  - A `BrokenPipe` write error exits 0 (`sonos watch | head`). Any other write error exits 1.
  - Ctrl-C uses the default SIGINT behaviour.
- **Polling fallback.** If any handle reports `WatchMode::Polling` at the end of the settle window, print one notice on stderr.
- **Unknown variants.** `PropertyChange` is `#[non_exhaustive]`, so `_ => None` skips unknown variants and logs them at debug level.
- **New speakers** added after startup are not picked up, because the SDK doesn't support it. This is documented as a limit.

## Files (sonos-cli, branch `feat/watch`)

- `src/cli/watch/mod.rs`: `run(system, config, global, args, out: &mut impl Write) -> ExitCode`.
  - Startup: iter, then groups, then `WatchSet::sync`.
  - Loop: filter → tracker → render → write.
- `src/cli/watch/subscribe.rs`: `WatchSet`.
  - Holds the `WatchHandle`s as `Box<dyn Any>`, keyed by (speaker, key). This mirrors `use_watch_cached` in `src/tui/hooks.rs:266`.
  - `sync()` returns the newly armed pairs. Speakers come from `system.speakers()`, which already leaves out satellites.
- `src/cli/watch/track.rs` (pure):
  - `Tracker`: holds the last value per key, the settle window, `--initial` and the `transitioning` rule.
  - `Filter::{All, Speaker, Group}::matches`.
  - `is_coordinator_owned`.
- `src/cli/watch/render.rs` (pure): `human(...)` and `json(...)` return `Option<String>`.
  - Reuse `track_display`, `playback_label`/`state_display` and `format_time_ms` from `src/cli/format.rs`.
  - Reuse the `PlayModeArg` names for `play_mode`.
- `src/cli/commands.rs`: the `Watch { json, initial, properties: Vec<WatchKey> }` variant, plus parse tests.
- `src/main.rs`: special-case `Watch` right after `SonosSystem::new()` (`main.rs:49-62`), the way `Config` is special-cased at `:45`.
- `src/cli/run.rs`: a `Commands::Watch` arm that returns a Validation error, keeping `run_command` total. Its one-string contract stays unchanged.
- `Cargo.toml`: add `serde_json = "1"` (already in the lockfile through other crates) and `chrono` (`clock` and `std` features only), for local `HH:MM:SS` and RFC 3339.

## Tests (offline; volumes ≤ 50 even in fixtures)

- **render:** every example above in human and JSON form.
  - Each JSON line must parse back with exactly the expected keys.
  - Also: no arrow when the previous value is unknown, signed bass, joined/left/standalone, and no color when `color=false`.
- **track:**
  - a first value inside the settle window is silent;
  - a first value after it prints with `previous=None`;
  - a second value carries the previous one;
  - `--initial` prints the baseline;
  - `transitioning` is skipped in human mode.
- **dedupe:** use `from_devices_offline_with_groups` with LR as coordinator and Kitchen as a member. `set_property(&kitchen, PlaybackState::Playing)` must give exactly one line, labelled `Living Room +1`.
- **filters:**
  - `-s Kitchen` includes LR's playback and group volume, and excludes Office's volume;
  - `-g "Living Room"` excludes a standalone speaker's volume.
- **pipeline:** `WatchSet::sync`, then `set_property(Volume::new(30))` and `set_group_property(GroupVolume::new(28))`, then run the loop into a `Vec<u8>`.
- **errors:** a writer that fails with `BrokenPipe` gives `ExitCode::SUCCESS`. `-p bogus` is rejected, and `--offline` gives a Validation error.

## Docs

- `docs/product/roadmap.md`: add **Milestone 11: Watch**. In "What v1 Is Not", change the `--json` row to: global `--json` is still excluded; `watch --json` is in M11.
- A new plan under `docs/plans/` that references M11, as CLAUDE.md requires. It is a copy of this plan.
- `docs/references/cli-commands.md`: syntax, flags, both formats, the JSON schema, property keys and limits.
- `README.md`: add a row to the commands table.
- `docs/goals.md`: the command reference.
- `docs/references/cli-guidelines.md`: a streaming-commands section (line output, BrokenPipe exits 0, SIGINT) and the `NO_COLOR` note.
- `CLAUDE.md`: the module tree.

## SDK follow-ups (not in this change; note them in the sdk roadmap)

1. Re-route member watches for coordinator-owned keys when topology changes. This is a real gap that also affects the TUI.
2. A `Speaker::watch_all()` helper.
3. A group id on `ChangeEvent`.

## Verification

1. Run the following and expect everything to pass and be clean:
   - `cargo test`
   - `cargo clippy --all-targets -- -D warnings`
   - `cargo fmt --check`
2. Live, against your speakers. Keep volume at 50 or below.
   - `cargo run -- watch`: nothing prints at startup. Then change the volume, play/pause and skip a track in the Sonos app; each change prints one line.
   - Group Kitchen into Living Room, then ungroup it. You should see `joined`/`left`, and playback lines should follow the new coordinator, with no duplicates.
   - `cargo run -- watch --json | jq .` prints valid objects as they happen.
   - `cargo run -- watch | head -3` exits 0 with no panic.
   - With `NO_COLOR=1`, or when piped, there is no color.
   - Try the `-s Kitchen`, `-g "Living Room"`, `-p volume` and `--initial` options.
3. Open a PR on `feat/watch` in sonos-cli. Release through the existing release-please flow; don't bump versions by hand.

## Revisions after the live run

Grouping Kitchen out of and back into a live Bedroom group showed three gaps, now fixed:

- **Repeats.** The new group id made the SDK report `group_volume 31 → 31`, `group_mute` and `group_volume_changeable` again. The tracker now skips a value equal to the last one.
- **A joining member's own transport.** Kitchen reported `playing` an `x-rincon:` track before the topology event said it had joined, so it briefly looked like a coordinator. Events are now held until the stream is quiet for 250 ms (1 s at most) and judged against the state after the burst. Coordinator-level events from a speaker whose track is `x-rincon:` (`PlaybackSource::GroupFollower`) are dropped as a backstop.
- **Sleep timer.** `sonos sleep 30m` never shows: AVTransport events carry only `SleepTimerGeneration`, and polling does not fetch the timer. This is listed as an SDK follow-up.
