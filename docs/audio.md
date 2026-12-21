# Audio and playback

[README](../README.md) · [Installation](installation.md) · [Roadmap](roadmap.md)

Source encoding, decoded PCM, and the ALSA/PipeWire output path are distinct.
An ALAC stream is lossless **as a source**; that alone does not establish
bit-perfect output. An AAC stream stays lossy even on a direct `hw:` path.

## Subscription and local playback

`stream:<song-id>` plays a full catalog track with an eligible Apple Music
subscription and a valid `music-user-token` (`preview:` plays unauthenticated
30-second catalog previews):

- **AAC-256 (default):** `melba-cdm` uses a Widevine CDM already installed by a
  browser (or `cdm_path` in `~/.config/melba/config.json`, CDM store under
  `~/.local/share/melba/cdm-store`), acquires a license via Apple's web
  endpoints, decrypts `ctrp` fMP4 segments, and decodes via Symphonia.
- **ALAC / lossless (optional):** a compatible user-supplied decrypt service
  supplies lossless audio; Melba never bundles or redistributes its runtime and
  falls back to AAC when unavailable. See [Wrapper control](wrapper.md) and
  [NOTICE.md](../NOTICE.md).

Run `melbad doctor` to check token validation, developer token, CDM, wrapper
reachability, and audio output.

## Output device choice

`melbad setup` and Settings → Audio save `audio_device` in
`~/.config/melba/config.json`:

| Choice | Behaviour |
|---|---|
| `auto` | Prefer direct USB/analog `hw:` output over HDMI; avoid the OS mixer when possible. |
| `hw:X,Y` | Open a specific ALSA hardware PCM directly; check `/proc/asound/cards` or `aplay -l` (card numbers can change across boots). |
| `default` | Route through PipeWire/PulseAudio (shared graph). |

Busy hardware devices stay visible in Settings as “in use”; selecting one asks
PipeWire/WirePlumber to release the card via
`org.freedesktop.ReserveDevice1.RequestRelease` before opening `hw:`. A 24-bit
source requires a device offering at least 24 valid bits (`msbits`); 16-bit-only
S/PDIF cannot satisfy it. Recorded 24-bit/96–192 kHz ALAC/PCM runs over direct
HDMI `hw:` on a Yamaha RX-V6A are in
[HDMI / AVR bit-perfect verification](../evidence/hdmi-avr-bitperfect.md).

## Output verdicts

Melba reports what the opened path actually established — never inferred from a
codec label or quality setting:

| Verdict | Meaning |
|---|---|
| `BITPERFECT` | Exclusive direct `hw:` open with granted rate/channels matching source and `msbits` ≥ source depth. |
| `PASSTHROUGH` | Shared PipeWire graph vouched clean (re-checked every 5 s): sole client on sink, no `audioconvert`/`audioresample`, matching rate, ≤ 24-bit source. |
| `SHARED` | Shared graph not meeting `PASSTHROUGH` conditions, or unreadable graph. |
| `MISMATCH` | Granted rate or valid sample depth below source requirements; exact output refused. |
| `CLAMPED` | Exact open unavailable (e.g. S16-only S/PDIF for 24-bit, channel mismatch). |
| `DSP` | Software gain below unity alters samples regardless of output path. |

`--require-bitperfect` refuses shared or mismatched output (`melbad serve` waits
for a compatible device/queue change instead of falling back).

```sh
melbad probe --json
melbad play <any-96khz-24bit-file.flac> --device hw:0,0 --require-bitperfect --verify
```

(Source checkouts include `fixtures/96k-24bit.flac` for this check.)
`--verify` prints a JSON receipt (example in
[slice01-format.json](../evidence/slice01-format.json)) and exits `0` only on
`BITPERFECT`. ALSA buffers are sized by duration so decode + write stay on one
thread; recovered underruns appear in `melbad now` (`xruns`; see
[HDMI dropout notes](../evidence/hdmi-audio-dropouts.md)). A receipt proves the
host output path Melba opened, not downstream receiver DSP or analog stages.

## Shared output (PipeWire) and HDMI receivers

PipeWire can pass 24-bit PCM unchanged (`F32P` holds 24 bits exactly; verified
on a 48 kHz 24-bit sink monitor capture) when Melba is the sole stream on the
sink, software volume is 100%, and per-track sample rates are allowed:

```
# ~/.config/pipewire/pipewire.conf.d/10-hires.conf
context.properties = {
    default.clock.rate = 48000
    default.clock.allowed-rates = [ 44100 48000 88200 96000 176400 192000 ]
}
```

Inspect live rates via `melbad doctor`, `pactl list sinks short`, or
`/proc/asound/cardN/pcmMp/sub0/hw_params`.

When an HDMI AV receiver mutes briefly while re-locking to a new sample rate,
configure WirePlumber (`0.5+` `.conf`) to prepend silence (sample count — e.g.
`96000` is 1 s at 96 kHz) and disable idle suspend:

```
# ~/.config/wireplumber/wireplumber.conf.d/52-hdmi-start-delay.conf
monitor.alsa.rules = [
  {
    matches = [ { node.name = "~alsa_output.pci-*hdmi*" } ]
    actions = {
      update-props = {
        api.alsa.start-delay = 96000
        session.suspend-timeout-seconds = 0
      }
    }
  }
]
```

Apply with `systemctl --user restart pipewire pipewire-pulse wireplumber`.

## Stream quality and labels

The player and `melbad now` always display the format **actually opened**
(never reporting AAC decoder PCM width as AAC encoded bit depth; ALAC metadata
comes from codec-specific MP4 config, guarded by `tests/source_format.rs`).

```sh
melbad config audio-quality            # inspect current setting
melbad config audio-quality aac        # AAC-256 only; never starts wrapper
melbad config audio-quality lossless   # lowest declared ALAC bitrate (e.g. 24-bit/48 kHz)
melbad config audio-quality hi-res     # highest declared ALAC bitrate (e.g. 24-bit/192 kHz)
melbad config audio-quality auto       # best rendition offered (default)
```

Variant choice reads each master playlist's `BANDWIDTH`/`AVERAGE-BANDWIDTH`
([hires-variant-selection.md](../evidence/hires-variant-selection.md)); missing
ALAC variants fall back to AAC with an `alac_fallback` diagnostic.

## Queue and desktop control

- **Context & Next up:** Opening an album or playlist replaces the queue with
  its original order, selected row, position, and play/pause intent in one
  command (`tests/transport.rs`). Clicking a later **Next up** row jumps
  directly without dropping the remaining context/shuffle plan; **Previous**
  history records only visited tracks.
- **Responsive skipping:** Manual **Next** / **Previous** presses supersede
  in-flight HTTP/wrapper/pipe loads immediately without debounce, leaving
  unrelated catalog/auth requests intact
  ([responsive selection spec](../specs/done/responsive-selection/README.md)).
- **Desktop & TUI lifetime:** `melbad` owns Linux MPRIS. Both `melba` and
  `melba-tui` coordinate through the shared frontend lease
  (`$XDG_STATE_HOME/melba/frontends.lock`), reusing an active `melbad` or
  starting `melbad serve --paused --exit-with-frontends` on demand. Normal
  close/Quit stops playback and shuts down `melbad` once the last frontend
  exits, unless background/tray mode (`melba background off`, `melba quit`) or
  a standalone `melbad serve` is running.
