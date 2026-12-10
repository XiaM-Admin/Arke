# Quick Look video seek key repeat

## Goal

Holding ← or → in Quick Look on a video must move the picture with the repeated 5 s steps
instead of freezing it and settling seconds later. A held key on a backward seek is the reported
case: the bar moves but the picture stays on the old frame until the key is released, then plays
from a spot that is not the one the bar showed.

## Background

`seek_quick_look_video` runs from the `MoveLeft` / `MoveRight` actions, once per key-down, with no
rate limit. Windows keyboard auto-repeat delivers a key-down roughly every 30 ms, and each one
sends a new `VideoCommand::Seek` to the host. Every seek flushes the decoder, so at that rate the
host is still decoding the previous target when the next command arrives; the frame is discarded
(`seek_epoch` no longer matches) and the queue of seeks drains after the key is released. Forward
seeks land on the next keyframe quickly, which is why → appears to follow and ← does not: a
backward seek decodes from the previous keyframe to the exact spot.

The seek bar already solves this for a drag: `scrub_video_to` sends at most one seek per
`SEEK_SAMPLE` and waits for the sampled seek's picture (or `SEEK_SETTLE`) before sending the next.
The arrow keys bypass that sampler (`seek_video_to` sends at once and clears the sampler fields),
so a held key repeats the failure the drag path was built to avoid.

The player's own `State`/`Frame` reports also carry the position at the time of sampling, which
for an in-flight backward seek is still the old spot. They currently overwrite `view.position_ms`
straight after a seek, so the bar can snap back and a repeated key computes its next step from the
old spot rather than the asked one.

## Requirements

- The first ←/→ press (no seek of this kind still waiting for its picture) keeps today's
  behaviour: the bar moves by 5 s and the seek is sent at once.
- A press that arrives while the last keyboard seek is still within its sample window does not
  send another seek at once. It moves the bar and the shown time by 5 s and records the newest
  target as the one to send next.
- The newest target is sent when the sample window ends (a later press or the trailing timer), so
  a held key sends at most one seek per `KEY_SEEK_INTERVAL` (150 ms) and the last target is sent
  no later than `KEY_SEEK_TRAIL` (200 ms) after the last press.
- While a seek is waiting for its picture (up to `SEEK_TARGET_HOLD`, 2 s), the player's `Frame`
  and `State` reports do not pull `view.position_ms` back to the pre-seek spot. A `Frame` at the
  asked spot clears the hold; a frame elsewhere may still replace the picture, but not the time.
- The same rules apply to → and ←: no direction-specific special case. The first frame that
  lands on the target ends the wait early for both.
- Closing Quick Look, switching items, or a new player generation clears any pending keyboard
  target, the hold, and the trailing timer.
- A seek from the bar, a release, or the first arrow after the sampler is free remains
  immediate; the drag sampler's own fields and release semantics do not change.
- No change to the player protocol, the host, or the 5 s step: this is UI-side coalescing.

## Acceptance Criteria

- [ ] Holding ← on a 1080p60 long-GOP video in Quick Look moves the picture and the time
      progressively (no 0.7 s freeze at the old frame) and settles on the final 5 s step within
      about 200 ms of release; the bar does not jump to 0 while the key is held beyond the
      accumulated steps.
- [ ] The same hold on → follows progressively and settles on its final step.
- [ ] Five arrow presses delivered back to back send one `Seek` immediately and one
      `Seek(last target)` after the trailing timer; the bar's time ends on the last target.
- [ ] A `State` or `Frame` report carrying the old position while a seek is in flight does not
      move the bar back; a frame at the target ends the wait.
- [ ] `cargo fmt --check`, `cargo clippy -p arke --all-targets`, and the related
      `cargo test -p arke` cases pass.
- [ ] The existing `arrow_keys_seek_within_the_video`,
      `dragging_the_seek_bar_seeks_the_picture`, and footer hint tests still pass (with clock
      advances between the taps where the test needs distinct presses).

## Non-goals

- No change to the 5 s step size, the seek bar's drag sampling, or the footer hints' meaning.
- No engine-side seek strategy (keyframe jumps, fast-seek flags); the host protocol stays as is.
- No new key binding, no visual indicator for "seeking".
- No change to resume-on-open (`Ready`'s `Seek(p) + Play`) or the player's `seek_epoch` guard.

## Notes

- Reproduced on the debug build with `seekcolor_hd60_longgop.mp4` (1080p60, 10 s GOP): holding
  ← for 1.5 s from 53 s froze the picture for ~700 ms, jumped to 0 s, then showed 0.2→1.4→0.3 s
  after release as the queued seeks drained. Holding → followed from 53 s to ~40 s with no freeze.
- The host measure on the same class of file shows each backward seek landing in 15–40 ms; the
  problem is the UI's command rate, not the engine's single-seek latency.
