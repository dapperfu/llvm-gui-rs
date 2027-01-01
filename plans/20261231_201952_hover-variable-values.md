# Hover values, array windows, and Settings

## Answers that shaped this plan

- Hover in the **source view** and the **Locals / Watch** tab.
- Hovering an **array name** opens a window: no subscript uses `[0]` through `[2*span]`; `name[i]` uses `i-span` through `i+span` and highlights `i`. Default `span` is 5 (11 rows).
- Hovering `buf[i]` as a whole (the subscript, not the name) shows the single element `buf[i]`. Hovering only `i` shows `i`.
- Compound expressions under the pointer are evaluated (`SIUL2.GPDO[LED_RED_PIN].R`, `status->x`).
- Tooltips only while the target is **Stopped**.
- Delay is user-set in milliseconds, default **250**. Mouse-over can be turned off.
- **Ctrl+,** and **Session > Settings…** open Settings.
- Settings: mouse-over enable, delay ms, array span, monospace font size, toolchain directory, refresh locals/watches on every stop, dark/light theme.
- Those values live in the **user** config (`~/.config/periscope/config.toml`), not `.periscope.toml`.
- Structs and pointers: type and summary, then the first few fields or the pointee.

## Current gaps

- `src/ui/source.rs` draws each line as one clickable label, so there is no identifier under the pointer.
- `src/ui/tabs.rs` dumps locals as one text block; `src/lldb/worker.py` snapshot locals are `name = value` strings, and `GetValue()` is often empty for arrays.
- `src/settings.rs` `AppConfig` only stores `toolchain` and `last_folder`. There is no Settings window; SSS-051 only requires remembering folder and toolchain.

## Behaviour

```mermaid
flowchart TD
  pointer[Pointer rests on a token]
  enabled{Mouse-over on and Stopped}
  delay[Wait hover_delay_ms]
  kind{Token kind}
  arrayName[Array name]
  other[Other expression]
  window[Inspect array window]
  scalar[Inspect one value]
  tip[Show tooltip]
  pointer --> enabled
  enabled -->|no| none[No value tooltip]
  enabled -->|yes| delay --> kind
  kind -->|array identifier| arrayName --> window --> tip
  kind -->|scalar, member, buf index| other --> scalar --> tip
```

**Source hit-test.** Keep one monospace galley per line. Map pointer x to a character index, tokenize the line (identifiers, numbers, strings, comments, punctuation), ignore comments and strings. From the identifier, grow a compound expression across `.`, `->`, and `[...]`. If that identifier is an array (from the inspect reply) and the pointer is on the name, request the array window; if the source has `[expr]` immediately after the name, evaluate `expr` as the centre index, otherwise centre at 0. Clamp the window to `[0, length)`.

**Locals / Watch.** Draw one row per local (and keep watch rows). Hovering a local or watch name uses the same inspect path. Array locals show a short summary such as `name = array[N]`; the window is in the tooltip, not a full dump of every element.

**Tooltip.** Scalar: `expr = value` plus type. Array: lines `name[k] = value`, with the centre row highlighted. Struct/pointer: summary, then a few children. Inspect uses `SBFrame.EvaluateExpression` with side effects off. Failed inspect shows LLDB's error in the tooltip. One in-flight hover request; ignore stale replies.

**Settings.** Window fields write through to `AppConfig` and apply at once for hover, delay, span, font, theme, and stop-refresh. A toolchain change takes effect on the next LLDB load; if the state is Loaded or Exited, reload the target. When "refresh on every stop" is off, still update frames, registers, and source location; skip locals and watches until the next stop with the option on, or until the user adds a watch.

## Implementation

Requirements first (atomicity: `.sdoc` before code). StrictDoc MCP is unavailable; edit the `.sdoc` files and regenerate HTML with `scripts/gen-reqs-html.sh`.

New IDs:

- SRS-017: hold-to-inspect values in source and Locals/Watch
- SRS-018: user Settings window
- SSS-034: source hover, delay, Stopped-only, array window
- SSS-046: Locals/Watch hover, same rules
- SSS-043: extend so locals are shown as rows that can be hovered
- SSS-051: extend user config with the new keys
- SSS-053: Ctrl+, and Session > Settings…
- IRS-021: structured `inspect` request/reply
- IRS-022: user `config.toml` keys
- TP-015: unit tests for tokenize, expression grow, array window clamp
- TP-016: QEMU inspect of a local/global after a stop
- TP-030: add hover and Settings to the manual UI check

Code:

- `src/lldb/worker.py`: `inspect` op; richer `_evaluate`; snapshot locals as structured rows if needed for the tab
- `src/lldb/session.rs`: deserialize inspect fields on `Reply`
- `src/debugger.rs`: `Kind::Inspect`, hover cache, honour `refresh_on_stop`
- New `src/hover.rs`: tokenizer, compound expression, window indices (policy, unit-tested)
- `src/ui/source.rs`, `src/ui/tabs.rs`, `src/ui/mod.rs`: hit-test, tooltip, Settings window, Ctrl+,, font and theme
- `src/settings.rs`: new `AppConfig` fields with serde defaults
- Tests in `src/hover.rs` and `tests/qemu_session.rs`
- `README.md`, `docs/usage.html`

Each product edit is its own commit, then push if a remote exists. Plan file is its own first commit. Comment `Reference` lines cite the plan path and requirement ids.

## Verification

- `cargo test` (unit + QEMU inspect when the toolchain and Hello_World_FreeRTOS are present)
- Run Periscope on the example, stop in a function with locals (HelloWorld2 `dk_blk_rgb_led_step` has `color` / `on` / `status`), hold on a name, confirm the tooltip; hover an array name and check the ±span window and highlight
- Open Settings with Ctrl+,, change delay and disable mouse-over, confirm behaviour
- This is a native egui app, so browser verification does not apply; the GUI check is a live run of `periscope`

## TODO

- [x] Save this plan to `plans/` and commit it
- [ ] Add SRS-017 and SRS-018 to `reqs/srs/SRS.sdoc`
- [ ] Add/extend SSS hover, locals rows, user config, and Settings requirements
- [ ] Add IRS-021 inspect and IRS-022 user config keys
- [ ] Add TP-015, TP-016, and extend TP-030
- [ ] Regenerate `reqs/html` with `scripts/gen-reqs-html.sh`
- [ ] Add `src/hover.rs` tokenizer, expression grow, and array-window helpers with unit tests; export from `lib.rs`
- [ ] Add worker `inspect` op with array window, struct children, and side-effect-free evaluate
- [ ] Deserialize inspect fields on `Reply` in `session.rs`
- [ ] Add Debugger inspect request/cache and honour `refresh_on_stop`
- [ ] Add `AppConfig` hover, delay, span, font, theme, and `refresh_on_stop` with defaults and a round-trip test
- [ ] Hit-test source tokens and show the hold tooltip
- [ ] Show locals as hoverable rows and hover Locals/Watch names
- [ ] Add Settings window, Ctrl+,, Session menu item, font, and theme
- [ ] Add QEMU integration coverage for inspect after a stop
- [ ] Update README and `docs/usage.html` for hover and Settings
