# Design reference

`ui-screens.html` is the design bundle (board "Redesign: Olifant client" is the target for the app).
To view it, unpack the `__bundler/manifest` entries; the app was checked against the rendered board
in light and dark.

## Where the app deliberately differs

| Design | App | Why |
| --- | --- | --- |
| Only a Dark toggle in the top bar | Also "System schemas" and "Disconnect" in the top bar | Needed features the board does not show |
| Toolbar: Run, Explain, Format | Also Run all, Cancel, Explain analyze | Needed features; **Format is not built yet** |
| Connection pill is a menu | Pill is display only | Switching connections is not built; use Disconnect |
| Search box "tables, columns and commands" | "Find an object (fuzzy)" | There are no commands to search yet |
| Table tab: Data / Structure / DDL as one tab | Structure opens the Overview tab, DDL opens a DDL tab | Structure and DDL are separate tabs in the app |
| Plan tab: Run ANALYZE banner on estimate plans | Estimate plans say "not run" | Analyze is its own button in the console |

## Dev signing

Debug builds are signed with a stable local certificate (`scripts/sign-dev.sh`, certificate kept in its own
keychain `olifant-dev`) so macOS keeps "Always Allow" for the profile password across rebuilds.
Run it after every `cargo build` before launching.
