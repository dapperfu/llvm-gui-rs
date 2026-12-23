# Attach over TCP from the menu bar, remove CAN, move to qemu-system-e200

## Decisions (from the user)

- Remove the SocketCAN selector and its requirements. `qemu-system-e200` no longer has the `canbus0` machine property.
- The QEMU binary is now `qemu-system-e200`.
- A **Session** menu in the menu bar has Connect…, Disconnect and Launch QEMU. Connect attaches LLDB over TCP to a session that is already running.
- The default target is `localhost:1234`, saved per folder as `remote`.
- Connect only when the user picks it: no automatic connect at startup.
- Attach and leave the target running (no halt). Disconnect detaches and never kills a session Periscope did not start.
- The build folder is accepted as a CLI argument. `periscope [BUILD_FOLDER]` already does this, so the only change is to make the usage text clearer.
- Run and the F-keys stay as they are (11).
- Hide the QEMU tab while attached to a session Periscope did not launch (12).

## TODO

- [x] Save this plan in `plans/`
- [x] Requirements: remove SRS-005, SSS-011, SSS-012 and IRS-012; drop CAN from SRS-011, SSS-050 and IRS-020; rename the binary in SSS-010; add attach requirements SRS-014, SSS-015, SSS-016, SSS-017 and IRS-013; update TP-002 and replace TP-011 with the attach test
- [x] qemu.rs: binary name, no CAN arguments, no interface discovery
- [x] settings.rs: remove `can_interface`, add `remote` (default `localhost:1234`)
- [x] debugger.rs: `attach(target)`, the `attached` flag, detach on stop_session, remove can_interfaces
- [x] ui: Session menu bar with Connect dialog, no CAN selector, QEMU tab hidden when attached
- [x] tests/qemu_session.rs: drop the CAN test, add an attach-to-external-QEMU test
- [ ] main.rs usage text
- [ ] Docs, README and packaging description
