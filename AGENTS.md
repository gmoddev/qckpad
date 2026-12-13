# QckPad

This is a fork of RENotepad. Retain LICENSE and upstream attribution. Keep the
native Win32 shell and file compatibility. New owned identifiers use PascalCase;
avoid renaming untouched upstream code just to change its style.

Use the shared NativeAppKit AI and design guides at
`C:/Users/aiden/Documents/ChatGPT/DOCKETPCSTUFF/NativeAppKit/docs/` for native
resource ownership, DPI, quiet errors and worker contracts. Adopt focused
boundaries rather than replacing the editor with the starter template.

Keep parsing and file/network work out of paint/input callbacks. Workers publish
immutable revision-tagged results. Never change source text or the user's undo
history just to apply colors. Keep file data separate from derived preview data.

Use apply_patch and CodexLock for edits. Use hidden/isolated tests. Do not inject
real input, activate windows, install software, register associations, or show
UAC while testing. Sustained local builds go to the trusted worker when admitted;
GitHub Windows CI is available when that worker is occupied.

Run the locked Rust tests, Clippy and relevant message-driven UI tests. Record
actual checks and performance limits. No em dashes in new user-facing text.
