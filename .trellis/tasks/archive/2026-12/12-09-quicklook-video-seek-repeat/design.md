# Design — Quick Look video seek key repeat

## Problem shape

A held arrow is a stream of `MoveLeft` / `MoveRight` actions. Each action calls
`Explorer::seek_quick_look_video`, which computes a target from `VideoView.position_ms` and calls
`seek_video_to`. `seek_video_to` clears `video_seek_sent` / `video_seek_sample` and sends
`VideoCommand::Seek` immediately. Nothing limits the stream, so the host's input player receives
a seek every ~30 ms while the UI holds the key.

The host's epoch guard (`vlc.rs`) is correct: it labels every displayed picture with the seek
epoch it was locked under, and the pump publishes only pictures matching the current epoch. That
means the cost of the flood is not a torn frame but **wasted pictures**: every seek advances the
epoch, so the picture that was about to arrive is dropped, and only after the last command does a
matching picture get through. Backward seeks are worse because each one decodes from the previous
keyframe (4–10 s of frames on a long-GOP file); forward seeks jump to the next keyframe and finish
sooner, which is the observed asymmetry.

Two more UI-side details compound it:

1. `VideoEvent::State` / `Frame` carry the host's **sampled playback position**, not the picture's
   PTS. While a backward seek is in flight the next report is still the old spot; the handler
   writes it into `view.position_ms`, so the bar snaps back and the next repeated press computes
   its target from that old spot.
2. There is no trailing send. If a repeated press is coalesced into a newest target, the target
   must be sent when the key stream stops; otherwise the bar shows a spot the engine never seeks
   to.

## State

Add to `Explorer` (`explorer.rs`), next to the drag sampler fields:

```rust
/// The spot the bar and the picture were last asked to show, and when. The player's own
/// reports carry the sampled position, which is behind a seek in flight; this keeps the bar
/// on the ask until a picture lands there (or `SEEK_TARGET_HOLD` passes).
pub(crate) video_seek_ask: Rc<Cell<Option<(u64, Instant)>>>,
/// The newest arrow target not sent yet. Only the last one matters; earlier samples were
/// already superseded.
pub(crate) video_key_seek_pending: Rc<Cell<Option<u64>>>,
/// The last arrow seek that is still inside its sample window (target, sent at).
pub(crate) video_key_seek_inflight: Rc<Cell<Option<(u64, Instant)>>>,
/// When the last arrow seek went out. Pacing uses this, not a landing: a cheap seek can land
/// between two repeats, and reopening the gate on its frame would restore the keyboard rate.
pub(crate) video_key_seek_at: Rc<Cell<Option<Instant>>>,
/// The trailing send for `video_key_seek_pending`; replaced by every coalesced press.
pub(crate) video_key_seek_flush: Option<Task<()>>,
```

`Rc<Cell<..>>` values are initialised with `Rc::default()` in `Explorer::new`; the `Task` is
`None`. `explorer_preview.rs` already owns the drag's `Rc<Cell>` fields in the same style.

Constants (near `SEEK_SAMPLE` / `SEEK_SETTLE` / `SEEK_LANDED_MS`):

```rust
/// A held arrow must not send a seek more often than this; a backward seek decodes from the
/// previous keyframe and would still be busy when the next command arrives.
const KEY_SEEK_INTERVAL: Duration = Duration::from_millis(150);
/// The final coalesced target is sent this long after the last press.
const KEY_SEEK_TRAIL: Duration = Duration::from_millis(200);
/// How long the bar may hold the asked spot while the engine has not shown it yet.
const SEEK_TARGET_HOLD: Duration = Duration::from_millis(2000);
```

(`Duration::from_millis`; the sketch above is illustrative.)

## Flow

### `seek_quick_look_video(delta, cx)` (arrows and footer hints)

1. Compute the target exactly as today (clamped to `0..=duration` when known), set
   `view.position_ms = target`, and set `VideoUiState::Paused` if it was `Ended`.
2. Set `video_seek_ask = Some((target, now))` **before** deciding to send: the bar must show the
   ask even when the command is deferred.
3. `busy = video_key_seek_at` is `Some(at)` with `at.elapsed() < KEY_SEEK_INTERVAL`.
   - `busy`: set `video_key_seek_pending = Some(target)`, schedule/replace
     `video_key_seek_flush` for `KEY_SEEK_TRAIL`, do **not** touch the player.
   - `not busy`: clear pending, cancel the trailing task, call `seek_video_to(target)`, then set
     `video_key_seek_inflight = Some((clamped target, now))` and `video_key_seek_at = Some(now)`.
4. `touch_controls` + `cx.notify()` in both paths.

The first press of a fresh stream is `not busy`, so a single ← is still sent at once. A new
press after the window (150 ms) is sent at once too, so a deliberate second tap is not delayed.

### `seek_video_to(position_ms, cx)` (bar release, immediate arrow, footer)

Keep its current clamp / `view.position_ms` / state handling and its clearing of the drag
sampler fields. Add `video_seek_ask.set(Some((position_ms, Instant::now())))` **after** the clamp.
Do not touch the keyboard fields here except through the caller; the drag release path must keep
`video_seek_sent` / `video_seek_sample` ending as `None` (the existing test and the next drag's
first sample rely on it).

### `flush_video_key_seek(cx)` (trailing timer)

- Take `video_key_seek_pending`; `None` → nothing (the target landed already).
- If Quick Look/video session is gone, or the bar is being dragged, drop it.
- Else call `seek_video_to(target)`, then set `video_key_seek_inflight` from the clamped
  `view.position_ms` and set `video_key_seek_at` to the current time. This reuses the same clamp
  and the same command.
- The task handle can stay `Some`; the next press replaces it.

### `handle_video_event` — `Frame`

After the existing `video_seek_sample` landing check:

- If `video_key_seek_inflight` is `Some((target, _))` and
  `position_ms.abs_diff(target) <= SEEK_LANDED_MS`, clear `video_key_seek_inflight`.
  If `video_key_seek_pending == Some(target)`, clear the pending too (the target that was
  waiting is the one on screen; no duplicate trailing send).
- If `video_seek_ask` is `Some((target, _))` and `position_ms` is within `SEEK_LANDED_MS`, clear
  the ask (the picture has arrived).
- Position write: if `scrubbing` is true, leave `view.position_ms` alone as today. Otherwise:
  - when the ask is fresh and this frame is **not** near it, keep `view.position_ms` on the ask
    but still `view.live.replace(image)`;
  - when the ask is fresh and near it (or no ask / ask expired), write the frame's
    `position_ms` as today.

The image replace must happen in all cases; only the **time** is held.

### `handle_video_event` — `State`

- State/playing updates remain.
- The position write is skipped while `scrubbing` is true (as today) **and** while
  `video_seek_ask` is fresh (`elapsed < SEEK_TARGET_HOLD`). The ask is cleared by a landing
  `Frame`, or becomes stale after the hold.

### Clearing

`stop_video_session` (the existing block that clears the drag sampler) also:
`video_key_seek_pending = None`, `video_key_seek_inflight = None`,
`video_key_seek_at = None`, `video_seek_ask = None`, `video_key_seek_flush = None`.

`flush_video_seek` (bar release) clears `video_key_seek_pending`, `video_key_seek_inflight`,
`video_key_seek_at` and the trailing task before `seek_video_to`, because a release supersedes
any keyboard target and a key right after the release should be sent at once.

## Why this fixes the asymmetry

The engine still does the same work per seek, and a single backward seek is still slower than a
single forward one. The difference is that the UI now sends **at most one** seek per 150 ms
instead of one per 30 ms, and it does not reopen the gate on a frame that lands between repeats.
The epoch guard then has a picture to publish between commands, so the screen follows the steps.
The trailing send guarantees the last step is not lost when the key stream stops.

## Compatibility / risk

- The key binding/actions are unchanged; only the rate of `VideoCommand::Seek` changes.
- Drag sampling is untouched; the shared fields are still cleared by `seek_video_to`, and the
  release test's `video_seek_sent/sample == None` still holds.
- `VideoEvent::State` from a **playing** video can be up to 250 ms old; holding the bar for 2 s
  at most keeps it on the ask. A slow engine that never lands shows the ask for 2 s, then the
  truth returns. That is the same trade the drag already makes.
- Frames that arrive away from the ask still replace the picture, so a long backward decode
  shows intermediate pictures rather than a frozen old frame.
- Tests: `arrow_keys_seek_within_the_video` must advance the clock between taps so each tap is
  outside `KEY_SEEK_INTERVAL` (the test now asserts the same five commands). New tests cover the
  coalesced burst and the position hold. The footer test asserts the shown time only, so it
  stays valid; its trailing send is not observed.
