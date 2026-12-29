# Golden/UI screenshot tests

`crates/app/src/visual_tests.rs` renders real NitroClip UI with egui and a
small CPU triangle rasteriser, so the tests need no window, GPU or display
server and run in the normal `cargo test --workspace` on Linux, macOS and
Windows.

Checked-in baseline PNGs live in `crates/app/tests/visual/baseline/`:

- `onboarding-1-clips.png` — first-run setup wizard, clips folder step.
- `onboarding-2-sound.png` — setup wizard, sound/shortcut step.
- `controls-gallery.png` — ui_kit controls (buttons, rows, switch, segmented,
  choice field, value field, text field, menu items, keycaps).

The rasteriser uses the app's bundled Hanken Grotesk and Phosphor fonts, the
Nitro dark palette, and reduced-motion mode for deterministic frames.

## Updating baselines

After an intentional visual change:

```sh
UPDATE_VISUAL_BASELINES=1 cargo test -p nitroclip visual_tests
```

Review the changed PNGs before committing them.

## On failure in CI

A mismatch writes `target/visual-diffs/<name>.actual.png` and
`target/visual-diffs/<name>.diff.png` (changed pixels painted red). The
`Check` workflow runs the snapshot tests separately on each platform and
uploads `target/visual-diffs/` as a `visual-diffs-<os>` artifact when the job
fails.
