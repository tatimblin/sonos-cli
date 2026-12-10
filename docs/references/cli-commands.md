# CLI Command Reference

This document is the authoritative reference for every `sonos` CLI command. For design rules and conventions, see [`cli-guidelines.md`](cli-guidelines.md). For a brief command table, see [`../goals.md`](../goals.md#cli-command-reference).

---

## Global Flags

These flags are accepted by every command.

| Flag | Short | Description |
|------|-------|-------------|
| `--help` | `-h` | Show command help and exit (exit 0) |
| `--version` | `-V` | Print `sonos <version>` and exit (exit 0) |
| `--quiet` | `-q` | Suppress all non-error stdout output |
| `--verbose` | `-v` | Raise log verbosity on stderr: `-v` info, `-vv` debug, `-vvv` trace (overrides `RUST_LOG`) |
| `--no-input` | — | Disable all interactive prompts; required in scripts |
| `--offline` | — | Accept cached data when no speaker responds (exit 0, no warning banner) |
| `--require-live` | — | Fail with no stdout (banner on stderr, exit 1) unless a speaker was actually reached |
| `--speaker NAME` | `-s` | Target a speaker (see [Targeting](#targeting)) |
| `--group NAME` | `-g` | Target a group (see [Targeting](#targeting)) |

`--offline` and `--require-live` conflict. Without either, a read command (`speakers`, `groups`, `status`) whose every request failed still prints its cached output, adds a warning banner on stderr, and exits 3.

Every run appends a log to `sonos.log` in the platform data directory (`~/.local/share/sonos/` on Linux, `~/Library/Application Support/sonos/` on macOS, `%LOCALAPPDATA%\sonos\` on Windows). At startup a log over 1 MiB is rotated to `sonos.log.1`, replacing the previous one.

Argument values are validated by clap: an out-of-range or unknown value prints clap's message (`error: invalid value '...' for '<ARG>': ...`) and exits 2. Not-found errors are followed by a platform-specific `hint:` block listing likely discovery causes (abbreviated `hint: ...` below).

---

## Targeting

Most commands operate on a group or speaker. Every command that targets a device accepts:

```
--speaker NAME    target a specific speaker by friendly name
--group NAME      target a group by name
```

If both flags are given, `--group` wins. If neither is given, the default group is used — set via `default_group` in the [config file](cli-guidelines.md#config-file-configtoml) or the `SONOS_DEFAULT_GROUP` environment variable. If no default is configured (or it no longer exists), the coordinator of the largest group is used, then any speaker.

Names given to `--speaker` / `--group` may be aliases (see [config alias](#config-alias)).

EQ and home theater commands (`bass`, `treble`, `loudness`, `sub`, `surround`, `night`, `speech`) operate on individual speakers only. Passing `--group` to them is a usage error (exit 2):

```
error: validation error: bass applies to a single speaker; use --speaker instead of --group
```

---

## Discovery & System

### speakers

List all speakers in the cache with their current state and volume.

```
sonos speakers
```

**Flags:** none

**Example:**

```bash
$ sonos speakers
Bedroom One       ▶ Playing   vol:65   (Living Room)
Beam              ▶ Playing   vol:80   (Living Room)
Kitchen One       ⏸ Paused    vol:50   (Kitchen)
```

**Errors:**

With no speakers discovered, the `hint:` block goes to stderr and `No speakers found` to stdout (exit 0). If every speaker request fails, the cached rows still print, followed by the unverified-output banner on stderr (exit 3; see `--offline` / `--require-live`).

---

### groups

List all groups in the cache with their current playback state and volume.

```
sonos groups
```

**Flags:** none

**Example:**

```bash
$ sonos groups
Living Room   ▶ Playing   Bohemian Rhapsody — Queen   vol:80
Kitchen       ⏸ Paused    Hotel California — Eagles    vol:50
```

**Errors:**

With no groups discovered, the `hint:` block goes to stderr and `No groups found` to stdout (exit 0). As with `speakers`, output that no speaker confirmed gets the unverified-output banner (exit 3).

---

### status

Show the current track, playback state, and volume for a group or speaker.

```
sonos status [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos status
Living Room  ▶ Playing  Bohemian Rhapsody — Queen  2:31/5:55  vol:80

$ sonos status --group "Kitchen"
Kitchen  ⏸ Paused  Hotel California — Eagles  4:12/6:30  vol:50
```

A home theater speaker lists its satellites below, in the order left surround,
right surround, sub:

```bash
$ sonos status --speaker Basement
Basement  ▶ Playing  Wildflowers — Tom Petty  1:02/3:30  vol:25
  Left surround • Sonos One
  Right surround • Sonos One
```

**Errors:**

```
error: group "Office" not found
hint: ...
```

---

## Playback

All playback commands accept `[--speaker NAME | --group NAME]`. If neither is given, the default group is targeted.

### play

Resume playback on the targeted group or speaker.

```
sonos play [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos play
Playing (Living Room)

$ sonos play --group "Kitchen"
Playing (Kitchen)
```

**Errors:**

```
error: group "Kitchen" not found
hint: ...
```

---

### pause

Pause playback on the targeted group or speaker.

```
sonos pause [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos pause
Paused (Living Room)

$ sonos pause --group "Kitchen"
Paused (Kitchen)
```

---

### stop

Stop playback on the targeted group or speaker.

```
sonos stop [--speaker NAME | --group NAME]
```

Unlike `pause`, `stop` clears the transport state. Resume with `sonos play`.

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos stop
Stopped (Living Room)
```

---

### next

Skip to the next track in the queue.

```
sonos next [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos next
Next track (Living Room)
```

**Errors:**

```
error: no next track in queue
```

---

### prev

Go back to the previous track or restart the current track.

```
sonos prev [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos prev
Previous track (Living Room)
```

---

### seek

Seek to a specific position in the current track.

```
sonos seek <HH:MM:SS> [--speaker NAME | --group NAME]
```

The position argument uses `HH:MM:SS` format. Single-digit hours are accepted (e.g., `0:02:30` for 2 minutes 30 seconds).

**Arguments:**

| Argument | Type | Required | Description |
|----------|------|----------|-------------|
| `<HH:MM:SS>` | string | yes | Target position in `H:MM:SS` or `HH:MM:SS` format |

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos seek 1:30:00
Seeked to 1:30:00 (Living Room)

$ sonos seek 0:02:30 --group "Kitchen"
Seeked to 0:02:30 (Kitchen)
```

**Errors:**

```
error: validation error: invalid position "0:05:70" — seconds must be 0–59
[exits 2]
```

---

### mode

Set the play mode for the targeted group or speaker.

```
sonos mode <normal|repeat|repeat-one|shuffle|shuffle-no-repeat> [--speaker NAME | --group NAME]
```

**Arguments:**

| Argument | Values | Description |
|----------|--------|-------------|
| `<MODE>` | `normal` | Play queue once through |
| | `repeat` | Repeat the entire queue |
| | `repeat-one` | Repeat the current track |
| | `shuffle` | Shuffle and repeat |
| | `shuffle-no-repeat` | Shuffle once, no repeat |

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos mode shuffle
Mode set to shuffle (Living Room)

$ sonos mode normal --group "Kitchen"
Mode set to normal (Kitchen)
```

**Errors:**

```
error: invalid value 'loop' for '<MODE>'
  [possible values: normal, repeat, repeat-one, shuffle, shuffle-no-repeat]
[exits 2]
```

---

## Volume & EQ

### volume

Set the volume for a group or speaker.

```
sonos volume <0-100> [--speaker NAME | --group NAME]
```

**Arguments:**

| Argument | Type | Required | Range | Description |
|----------|------|----------|-------|-------------|
| `<LEVEL>` | integer | yes | 0–100 | Target volume level |

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos volume 50
Volume set to 50 (Living Room)

$ sonos volume 75 --group "Kitchen"
Volume set to 75 (Kitchen)

$ sonos volume 30 --speaker "Bedroom One"
Volume set to 30 (Bedroom One)
```

**Errors:**

```
error: invalid value '150' for '<LEVEL>': 150 is not in 0..=100
[exits 2]
```

---

### mute

Mute a group or speaker.

```
sonos mute [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos mute
Muted (Living Room)

$ sonos mute --speaker "Kitchen One"
Muted (Kitchen One)
```

---

### unmute

Unmute a group or speaker.

```
sonos unmute [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos unmute
Unmuted (Living Room)
```

---

### bass

Set the bass level for a specific speaker. This command operates on individual speakers only — group targeting is not supported.

```
sonos bass <-10..10> --speaker NAME
```

**Arguments:**

| Argument | Type | Required | Range | Description |
|----------|------|----------|-------|-------------|
| `<LEVEL>` | integer | yes | -10 to 10 | Target bass level |

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--speaker NAME` | string | yes | Target speaker by friendly name |

**Example:**

```bash
$ sonos bass 3 --speaker "Beam"
Bass set to 3 (Beam)

$ sonos bass -2 --speaker "Bedroom One"
Bass set to -2 (Bedroom One)
```

Negative levels are parsed as values, not flags, so no `--` separator is needed (same for `treble`).

**Errors:**

```
error: invalid value '15' for '<LEVEL>': 15 is not in -10..=10
[exits 2]

error: validation error: --speaker is required for bass
[exits 2]

error: validation error: bass applies to a single speaker; use --speaker instead of --group
[exits 2]
```

---

### treble

Set the treble level for a specific speaker. This command operates on individual speakers only — group targeting is not supported.

```
sonos treble <-10..10> --speaker NAME
```

**Arguments:**

| Argument | Type | Required | Range | Description |
|----------|------|----------|-------|-------------|
| `<LEVEL>` | integer | yes | -10 to 10 | Target treble level |

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--speaker NAME` | string | yes | Target speaker by friendly name |

**Example:**

```bash
$ sonos treble 5 --speaker "Kitchen One"
Treble set to 5 (Kitchen One)
```

**Errors:**

```
error: invalid value '-15' for '<LEVEL>': -15 is not in -10..=10
[exits 2]

error: validation error: --speaker is required for treble
[exits 2]

error: validation error: treble applies to a single speaker; use --speaker instead of --group
[exits 2]
```

---

### loudness

Enable or disable loudness compensation for a specific speaker. This command operates on individual speakers only — group targeting is not supported.

Loudness compensation boosts bass and treble at low volumes to counteract the way human hearing perceives sound.

```
sonos loudness <on|off> --speaker NAME
```

**Arguments:**

| Argument | Values | Description |
|----------|--------|-------------|
| `<STATE>` | `on` | Enable loudness compensation |
| | `off` | Disable loudness compensation |

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--speaker NAME` | string | yes | Target speaker by friendly name |

**Example:**

```bash
$ sonos loudness on --speaker "Beam"
Loudness enabled (Beam)

$ sonos loudness off --speaker "Kitchen One"
Loudness disabled (Kitchen One)
```

**Errors:**

```
error: invalid value 'yes' for '<STATE>'
  [possible values: on, off]
[exits 2]

error: validation error: --speaker is required for loudness
[exits 2]

error: validation error: loudness applies to a single speaker; use --speaker instead of --group
[exits 2]
```

---

## Home Theater

Settings on a soundbar with bonded surrounds or a sub. Like the EQ commands they
target one speaker (`--speaker`, the soundbar's room name) and reject `--group`.
`sub` and `surround` check the topology first: a soundbar accepts these settings
even with no such hardware bonded, so without the check the command would
silently do nothing.

### sub

Set the sub level, or turn the sub on or off.

```
sonos sub <-15..15|on|off> --speaker NAME
```

**Example:**

```bash
$ sonos sub 3 --speaker "Living Room"
Sub level set to +3 (Living Room)

$ sonos sub off --speaker "Living Room"
Sub off (Living Room)
```

**Errors:**

```
error: Basement has no sub
[exits 1]

error: invalid value '16' for '<VALUE>': expected a level from -15 to 15, on, or off
[exits 2]
```

---

### surround

Set the surround level, or turn the surrounds on or off. Sonos keeps separate
levels for music and TV; the music level is set unless `--tv` is given. `on`
and `off` switch the surrounds for both.

```
sonos surround <-15..15|on|off> [--tv] --speaker NAME
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--speaker NAME` | string | yes | The soundbar's room name |
| `--tv` | bool | no | Set the level used while playing TV |

**Example:**

```bash
$ sonos surround 3 --speaker Basement
Music surround level set to +3 (Basement)

$ sonos surround 8 --tv --speaker Basement
TV surround level set to +8 (Basement)

$ sonos surround off --speaker Basement
Surrounds off (Basement)
```

**Errors:**

```
error: Kitchen has no surrounds
[exits 1]

error: validation error: --tv applies to a level; surrounds switch on and off for TV and music together
[exits 2]
```

---

### night

Turn night mode on or off: loud passages get quieter and quiet ones louder, for
late-night TV.

```
sonos night <on|off> --speaker NAME
```

```bash
$ sonos night on --speaker Basement
Night mode on (Basement)
```

---

### speech

Turn speech enhancement on or off, for clearer dialogue.

```
sonos speech <on|off> --speaker NAME
```

Newer soundbars (Arc Ultra) have levels 1 to 4 (low to max); older ones have only
on. `on` reads the speaker first and leaves a soundbar that is already on at its
level, so it never lowers one set to 3 in the Sonos app. From off it sets level 1.
`off` always switches it off.

```bash
$ sonos speech on --speaker Basement
Speech enhancement on (Basement)
$ sonos speech on --speaker Den
Speech enhancement already on (level 3) (Den)
```

---

## Queue

`queue` is a subcommand with optional sub-subcommands. Running `sonos queue` with no sub-subcommand shows the current queue.

### queue

Show the number of tracks in the current queue for a group or speaker. (Listing individual tracks is not implemented yet.)

```
sonos queue [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos queue
Living Room — 3 tracks

$ sonos queue --group "Kitchen"
queue is empty (Kitchen)
```

---

### queue add

Add a URI to the end of the queue.

```
sonos queue add <URI> [--speaker NAME | --group NAME]
```

URIs use the Sonos URI format. For example: `x-sonosapi-radio:...` for a radio stream or `x-file-cifs:...` for a local file.

**Arguments:**

| Argument | Type | Required | Description |
|----------|------|----------|-------------|
| `<URI>` | string | yes | Sonos URI of the track or stream to add |

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos queue add "x-file-cifs://nas/music/track.mp3" --group "Kitchen"
Added to queue (Kitchen)
```

**Errors:**

```
error: invalid URI format
```

---

### queue clear

Clear the entire queue for a group or speaker. This action cannot be undone.

```
sonos queue clear [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

When running in an interactive terminal, this command prompts for confirmation. Pass `--no-input` to skip the prompt in scripts.

**Example:**

```bash
$ sonos queue clear
Clear queue for Living Room? [y/N] y
Queue cleared (Living Room)

$ sonos queue clear --no-input
Queue cleared (Living Room)
```

---

## Grouping

### join

Add a speaker to an existing group.

```
sonos join --speaker NAME --group NAME
```

Both `--speaker` and `--group` are required. After joining, the speaker plays in sync with the rest of the group.

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--speaker NAME` | string | yes | Speaker to add to the group |
| `--group NAME` | string | yes | Group to join |

**Example:**

```bash
$ sonos join --speaker "Bedroom One" --group "Living Room"
Bedroom One joined Living Room
```

**Errors:**

```
error: speaker "Bedroom One" not found
hint: ...

error: group "Living Room" not found
hint: ...
```

---

### leave

Remove a speaker from its current group. The speaker becomes a standalone single-speaker group.

```
sonos leave --speaker NAME
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--speaker NAME` | string | yes | Speaker to remove from its group |

**Example:**

```bash
$ sonos leave --speaker "Bedroom One"
Bedroom One left Living Room
```

**Errors:**

```
error: speaker "Bedroom One" not found
hint: ...

error: validation error: --speaker is required for leave
[exits 2]
```

---

## Sleep Timer

`sleep` is a subcommand with an optional `cancel` sub-subcommand. Running `sonos sleep <DURATION>` sets a timer; `sonos sleep cancel` cancels it.

### sleep

Set a sleep timer. Playback will stop automatically after the duration expires.

```
sonos sleep <DURATION> [--speaker NAME | --group NAME]
```

Duration format uses a number followed by a unit: `m` for minutes, `h` for hours. Examples: `30m`, `1h`, `90m`.

**Arguments:**

| Argument | Type | Required | Examples | Description |
|----------|------|----------|---------|-------------|
| `<DURATION>` | string | yes | `30m`, `1h`, `90m` | Time until playback stops |

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos sleep 30m
Sleep timer set for 30 minutes (Living Room)

$ sonos sleep 1h --group "Kitchen"
Sleep timer set for 1 hour (Kitchen)
```

**Errors:**

```
error: validation error: invalid duration "30" — use a unit suffix: 30m or 1h
[exits 2]
```

---

### sleep cancel

Cancel the active sleep timer.

```
sonos sleep cancel [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--group NAME` | string | no | Target group by name |
| `--speaker NAME` | string | no | Target speaker by name |

**Example:**

```bash
$ sonos sleep cancel
Sleep timer cancelled (Living Room)
```

**Errors:**

```
error: no active sleep timer (Living Room)
```

---

## Watching

### watch

Stream state changes, one line each, until Ctrl-C. Nothing prints at startup:
each property's first value is a silent baseline, and only what changes after
that is shown.

```
sonos watch [--json] [--initial] [--diagnostics] [-p PROPERTY]... [--speaker NAME | --group NAME]
```

**Flags:**

| Flag | Type | Required | Description |
|------|------|----------|-------------|
| `--json` | bool | no | One JSON object per line (NDJSON) instead of text |
| `--initial` | bool | no | Also print each property's value at startup |
| `--property KEY`, `-p KEY` | key | no | Only these properties; repeatable |
| `--diagnostics` | bool | no | Also print the raw UPnP variables the speakers send, typed or not; see [Diagnostics](#diagnostics) |
| `--speaker NAME` | string | no | The speaker's own properties, plus playback and group properties of its current group, and the household's |
| `--group NAME` | string | no | The group's playback and group properties, its members' own properties, and the household's |

With neither `--speaker` nor `--group`, every speaker is watched. `--group` wins
when both are given. Filters follow regrouping: `--speaker Kitchen` shows the
playback of whatever group Kitchen is in now. Household values (alarms, favorites,
playlists, the software update) belong to every speaker, so both filters keep them.

`--offline` and `--quiet` are usage errors (exit 2). `--require-live` exits 1
if no speaker has reported anything within 3 seconds; without it, a warning goes
to stderr and watching continues.

**Properties.** `-p` takes the SDK property keys, which are also the second column
of the text output and the JSON `type`. "Reported by" is where a value lives:
**speaker** values are each speaker's own; **group** values are the group's,
reported once under its coordinator; **household** values are the same on every
speaker, so they are watched once and printed once (see [Household](#household)).

| Key | Reported by | Text |
|-----|-------------|------|
| `volume` | speaker | `32 → 35` |
| `mute` | speaker | `muted` / `unmuted` |
| `bass`, `treble` | speaker | signed, `+2 → -1` |
| `loudness` | speaker | `on` / `off` |
| `balance` | speaker | `center`, `left 20`, `right 100`; `center → right 20` |
| `output_fixed` | speaker | `fixed` / `variable` (a line-out at full level ignores volume) |
| `trueplay` | speaker | `on` / `off` |
| `trueplay_available` | speaker | `available` / `unavailable` (a Trueplay tuning exists) |
| `sub_enabled`, `surround_enabled`, `night_mode`, `speech_enhancement`, `speech_enhance_enabled` | speaker | `on` / `off` (`speech_enhancement` is `on` at any level 1–4) |
| `sub_level`, `surround_level`, `music_surround_level`, `height_channel_level` | speaker | signed level, `+3 → -2` |
| `surround_mode` | speaker | `ambient` / `full` |
| `audio_delay` | speaker | `0`–`5` |
| `optical_connected` | speaker (soundbars, Amp) | `connected` / `disconnected` |
| `ir_repeater` | speaker (soundbars, Amp) | `on` / `off` / `disabled` |
| `led_feedback` | speaker (soundbars, Amp) | `on` / `off`; not evented, see below |
| `line_in_connected` | speaker (line-in models) | `connected` / `disconnected` |
| `line_in_level` | speaker (line-in models) | `1 → 4`; `4/6` when left and right differ |
| `status_light` | speaker | `on` / `off` |
| `button_lock` | speaker | `locked` / `unlocked` |
| `mic_enabled` | speaker (models with a microphone) | `on` / `off` |
| `battery` | speaker (Roam, Move) | `85%, charging` / `85%, not charging` |
| `room_name` | speaker | the room's name, after a rename |
| `software_version` | speaker | `85.0-64200` |
| `bonded_set` | speaker | `standalone`, `stereo pair: left, right`, `home theater: main, left surround, right surround, sub` |
| `group_membership` | speaker | `joined Living Room`, `left Living Room`, `standalone`, `coordinator, +2 members` |
| `playback_state` | group | `playing` / `paused` / `stopped` |
| `current_track` | group | `Artist - Title` |
| `next_track` | group | `Artist - Title`; `none` |
| `media_source` | group | the source's name (`KEXP`), else its kind (`queue`, `tv`, `line in`, `app stream`, `stream`, `track`), else its URI; `nothing loaded` |
| `queue_position` | group | `track 3 of 12`; `empty` |
| `queue` | group | `224 tracks`; `empty`. **Not in the default set**: only with `-p queue` |
| `play_mode` | group | names as in `sonos mode` |
| `valid_play_modes` | group | the modes the source allows, as the speaker names them: `SHUFFLE, REPEAT, CROSSFADE`; `none` |
| `crossfade_mode` | group | `on` / `off` |
| `position` | group | `1:23 / 4:56`; `1:23` for a stream with no duration |
| `sleep_timer` | group | `29:58 left` / `off` |
| `transport_actions` | group | the actions the source allows: `Set, Stop, Pause, Play, Next` |
| `transport_status` | group | `ok` / `error_occurred` |
| `alarm_running` | group | `running` / `not running` |
| `snooze_running` | group | `snoozing` / `not snoozing` |
| `group_name` | group | `Living Room + 1` |
| `group_volume` | group | `30 → 28` |
| `group_mute` | group | `muted` / `unmuted` |
| `group_volume_changeable` | group | `adjustable` / `fixed` |
| `alarms` | household | `3 alarms (2 enabled)`; `no alarms` |
| `favorites` | household | `12 favorites`; `no favorites` |
| `playlists` | household | `3 playlists`; `no playlists` |
| `software_update` | household | `update 98.1-83231 available, 2 speakers behind`; `98.1-83231, every speaker has it`; `no update` |

Every key but `queue` is shown by default; `-p` only narrows. `queue` is left out
because each edit carries the whole queue (hundreds of tracks in `--json`) and makes
the SDK read every track again; `queue_position` already shows the track count
change. `position` is read when playback
starts, stops or changes track, so it shows where a track paused rather than
ticking along. Speakers do not announce sleep timer changes, so `sleep_timer`
appears only when something else reads the timer; setting one with `sonos sleep`
does not show. Group properties are printed once, labelled with
the group: its coordinator's name and `+N` for its other members. A value equal to
the last one printed is skipped, as happens when a regroup makes the speakers
report every group value again. The text output
leaves out the brief `transitioning` state between tracks, and the group volume
and mute of a speaker alone in its group, which repeat its own; `--json` keeps both.

Some keys exist only on some models: `optical_connected`, `ir_repeater` and
`led_feedback` on soundbars and the Amp, `line_in_connected` and `line_in_level`
on speakers with a line-in (Connect, Connect:Amp, Amp, Port, Play:5, Five, Era
100/300). Other speakers are skipped without a warning. `battery` and `mic_enabled`
are watched everywhere but only a speaker with a battery or a microphone reports
them.

`led_feedback` is not evented: a speaker sends nothing when it changes. `watch`
reads it once at startup, so a change made in the Sonos app afterwards does not
show until `watch` is restarted. `status_light` and `button_lock` are read again
after every DeviceProperties event, so they show within a moment. `next_track`,
`valid_play_modes`, `alarm_running`, `snooze_running`, `optical_connected`,
`line_in_connected`, `mic_enabled` and `software_update` have no read action: they
appear with the speaker's first event, never while it is polled. `room_name`,
`software_version`, `bonded_set` and `group_name` are read with the topology before
the watches start, and the SDK reports only what changes after that, so `--initial`
does not print them; a rename, update or regroup does.

<a id="household"></a>**Household.** `alarms`, `favorites`, `playlists` and
`software_update` belong to the household: every speaker serves the same list.
`watch` follows each once, through one speaker (the SDK picks the one with the
lowest id), and prints each change once, labelled `household` instead of a speaker
or group. The text shows a summary; `--json` carries the whole list.
`software_update` counts the speakers whose `software_version` is older than the
update offered; with no speaker's version known yet it says only
`update 98.1-83231 available`. Sonos does not say which models an update is for, so
a speaker that cannot take it (an older S1-era player) still counts as behind.

**Example:**

```bash
$ sonos watch
14:03:22  Living Room       volume                32 → 35
14:03:25  Living Room +1    playback_state        playing
14:03:25  Living Room +1    current_track         Radiohead - Reckoner
14:03:31  Living Room +1    group_volume          30 → 28
14:03:40  Kitchen           group_membership      joined Living Room
14:05:02  household         alarms                3 alarms (2 enabled)
```

The time is local. It is dimmed on a terminal, and plain when piped or when
`NO_COLOR` is set. Names, titles and other text from the speakers print with each
control character (line break, tab, escape) as a space; `--json` carries them as sent.

**JSON.** Each line is one compact object. `v` is the schema version, `time` is
RFC 3339 UTC, `previous` is `null` when unknown, and `group` appears only on
group properties, where `speaker` is the coordinator. A household line has
`household` in place of `speaker`: `{"via": {"id": ..., "name": ...}}`, the speaker
it was read through. Every other line has `speaker` and no `household`:

```bash
$ sonos watch --json
{"v":1,"time":"2026-12-09T22:03:22.481Z","type":"volume","speaker":{"id":"RINCON_A","name":"Living Room"},"value":35,"previous":32}
{"v":1,"time":"2026-12-09T22:03:25.102Z","type":"playback_state","speaker":{"id":"RINCON_A","name":"Living Room"},"group":{"id":"RINCON_A:12","name":"Living Room"},"value":"playing","previous":"paused"}
{"v":1,"time":"2026-12-09T22:03:25.140Z","type":"current_track","speaker":{"id":"RINCON_A","name":"Living Room"},"group":{"id":"RINCON_A:12","name":"Living Room"},"value":{"title":"Reckoner","artist":"Radiohead","album":"In Rainbows","album_art_uri":null,"uri":"x-sonos-spotify:..."},"previous":null}
{"v":1,"time":"2026-12-09T22:03:40.015Z","type":"group_membership","speaker":{"id":"RINCON_K","name":"Kitchen"},"value":{"group_id":"RINCON_A:13","group_name":"Living Room","is_coordinator":false},"previous":{"group_id":"RINCON_K:4","group_name":"Kitchen","is_coordinator":true}}
{"v":1,"time":"2026-12-09T22:05:02.318Z","type":"alarms","household":{"via":{"id":"RINCON_A","name":"Living Room"}},"value":[{"id":4,"start_time":"07:00:00","duration":"02:00:00","recurrence":"WEEKDAYS","enabled":true,"room":"RINCON_A","program_uri":"x-rincon-buzzer:0","play_mode":"shuffle_no_repeat","volume":25,"include_linked_zones":false}],"previous":[]}
```

Values are numbers, booleans, lowercase snake_case strings, or these shapes:

| Key | JSON value |
|-----|------------|
| `position` | `{"position_ms", "duration_ms"}` |
| `current_track`, `next_track` | `{"title", "artist", "album", "album_art_uri", "uri"}`, each a string or `null` |
| `sleep_timer` | `{"remaining_ms"}`, `null` when off |
| `group_membership` | `{"group_id", "group_name", "is_coordinator"}` |
| `balance` | `{"left", "right", "position"}`: channel volumes 0–100, position -100 (left) to 100 (right) |
| `line_in_level` | `{"left", "right"}` |
| `battery` | `{"level", "charging", "temperature_c"}`; `charging` is `charging`, `not_charging` or `unknown` |
| `bonded_set` | `{"kind", "members": [{"id", "channels", "role"}]}`; `kind` is `standalone`, `stereo_pair`, `home_theater` or `with_sub`; `role` is `main`, `left`, `right`, `left_surround`, `right_surround`, `sub` or `other` |
| `media_source` | `{"uri", "title", "source"}`; `source` is `queue`, `tv`, `line_in`, `app_stream`, `stream`, `track`, `group_follower`, `other`, or `null` with nothing loaded |
| `queue_position` | `{"track", "total"}` |
| `queue` | `{"update_id", "tracks": [{"position", "title", "artist", "album", "album_art_uri", "uri", "duration_ms"}]}` |
| `valid_play_modes`, `transport_actions` | an array of strings, as the speaker names them |
| `ir_repeater` | `"on"`, `"off"` or `"disabled"` |
| `transport_status` | `"ok"`, `"error_occurred"`, or another status as sent |
| `speech_enhancement` | `true` at any level 1–4 |
| `alarms` | an array of `{"id", "start_time", "duration", "recurrence", "enabled", "room", "program_uri", "play_mode", "volume", "include_linked_zones"}`; `recurrence` as Sonos writes it (`ONCE`, `WEEKDAYS`, `ON_135`), `room` a speaker id |
| `favorites` | an array of `{"id", "title", "uri", "album_art_uri", "description", "kind"}`; `kind` is `instant_play`, `shortcut`, another value as sent, or `null` |
| `playlists` | an array of `{"id", "title", "uri", "album_art_uri"}` |
| `software_update` | `{"available": {"version", "kind", "url"} or null, "behind": [{"id", "name"}] or null}`; `behind` is `null` when no speaker's version is known, and always `null` in `previous` |
| `diagnostic` | see [Diagnostics](#diagnostics) |

Alarms and favorites leave out their DIDL-Lite metadata. Programs should skip a
`type` they do not know: new properties add new types without a new `v`. Lines are written
as they happen, so `sonos watch --json | jq .` and log shippers (Vector, Fluent Bit,
Promtail) read them live. Each change is held until the speakers go quiet for a
quarter second (a second at most), so a speaker joining a group is judged by the
group it joined rather than by its transport's report from a moment before.

**Diagnostics.** `--diagnostics` adds a line for every evented UPnP variable the
speakers send, including the ones `watch` has no property for (see the SDK's
`docs/STATUS.md`, "Diagnostic-only variables"). It is off by default and only adds
lines: everything `watch` prints without it still prints.

```bash
$ sonos watch --diagnostics --initial -s Basement
14:03:22  Basement          diag                     RenderingControl/Volume[LF]  100
14:03:22  Basement          diag                     RenderingControl/SubPolarity  0
14:03:22  Basement          diag                     AVTransport/CurrentPlayMode  NORMAL
14:03:22  Basement          diag                     ZoneGroupTopology/ZoneGroupState  <ZoneGroupState><ZoneGroups><ZoneGroup Coordinator="RINCON_A" ID="RINCON_A:12">…
```

- The text line names the service and the variable, with the channel in brackets
  for RenderingControl levels (`Volume[LF]`). A value longer than 80 characters is
  cut and ends in `…`; line breaks, tabs and other control characters become
  spaces, and an empty value shows as `""`.
- `--json` writes `"type":"diagnostic"` with the whole value, however long
  (`ZoneGroupState` is about 6 KB):
  `{"v":1,...,"type":"diagnostic","speaker":{...},"value":{"service":"RenderingControl","variable":"SubPolarity","channel":null,"value":"0"},"previous":null}`.
  `channel` is `null` except on RenderingControl levels; `previous` is always `null`.
- Each variable's first value from each speaker is a silent baseline unless
  `--initial` is given, whenever it arrives: a speaker that started out polling
  and sends its first NOTIFY minutes later does not flood the output with every
  variable of the service. After that a variable prints each time its value
  changes. The SDK reports a variable only when it differs from
  the last value that speaker sent, so a NOTIFY that repeats unchanged values
  prints nothing, and `watch` adds no dedupe of its own.
- Diagnostics open no subscription. They report the NOTIFYs of the services the
  watched properties subscribe to: with no `-p`, RenderingControl, AVTransport,
  GroupRenderingControl, ZoneGroupTopology and DeviceProperties on every speaker,
  HTControl and AudioIn on the speakers that have them, and AlarmClock and
  ContentDirectory on the one speaker the household values are read through.
  Fewer when `-p` narrows the properties (ZoneGroupTopology is always there, since
  `watch` always follows group membership). Queue appears only with `-p queue`,
  and nothing subscribes to GroupManagement. Polls carry no variables, so nothing
  appears while the SDK is polling.
- A group's AVTransport and GroupRenderingControl variables come from its
  coordinator and are labelled with the group, like playback properties. Unlike
  them, a member's own variables are never dropped, and every speaker reports the
  household's ZoneGroupTopology variables from its own subscription, so a regroup
  prints a `ZoneGroupState` line per speaker.
- `--speaker` shows the speaker's own variables and its group's AVTransport and
  GroupRenderingControl variables; `--group` shows the group's and its members'.
  Both keep the AlarmClock and ContentDirectory variables, which are the
  household's, like the `alarms`, `favorites` and `playlists` they carry. They are
  labelled with the speaker they are read through.
- `-p diagnostic` is not accepted: `-p` names typed properties, and
  `--diagnostics` is the switch.

**Stopping:** Ctrl-C ends the run. A closed pipe (`sonos watch | head`) exits 0.

**Limits:** speakers added to the network after `watch` starts are not picked up;
restart it to include them. When UPnP events cannot reach this machine the SDK
polls instead, and a one-line note goes to stderr: changes then arrive a few
seconds late.

---

## Configuration

`config` commands never contact a speaker, so they run without discovery. With no action, `sonos config` prints its help and exits 2.

### config alias

List, set, or clear short aliases for speaker and group names. Aliases are accepted anywhere `--speaker` / `--group` take a name and match case-insensitively.

```
sonos config alias                 # list aliases
sonos config alias <NAME> <ALIAS>  # set (or replace) the alias for NAME
sonos config alias <NAME>          # clear the alias for NAME
```

**Example:**

```bash
$ sonos config alias "Living Room" lr
Alias set: lr → Living Room

$ sonos config alias
lr → Living Room

$ sonos config alias "Living Room"
Alias cleared: lr → Living Room
```

With no aliases, the list prints `No aliases configured`.

**Errors:**

```
error: validation error: alias must not contain whitespace
[exits 2]

error: validation error: alias "lr" is already used by "Living Room"
[exits 2]

error: validation error: no alias configured for "Kitchen"
[exits 2]

error: configuration error: refusing to overwrite <path>/config.toml, which could not be loaded; fix or remove it, then retry
[exits 1]
```

The last error appears when the config file exists but cannot be read or parsed: every command then warns and runs with default settings, and nothing overwrites the broken file.
