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

## UI redesign status (change `olifant-ui-redesign`)

Source of truth: `docs/design/ui-implementation-spec.md`. Verified in the running app on macOS against the Postgres 18 fixture (screens in light, theme switch and start page in dark); logic covered by unit and docker tests.

Built: tokens and bundled Inter / JetBrains Mono, shared components, shell (title bar, Explorer, tab strip, status bar), start page with row states and Jump back in, Connections dialog, Explorer tree with menus, Rename and Drop (including the database in use), search palette, console (Format, results strip, History, Copy/Export), table tab (Data, Structure, DDL, review panel), plan tab (single finding with Run ANALYZE), server, database and schema overviews.

Deviations: Overview "Details" for functions shows the argument list (the catalog has no return type yet); "Jump back in" reopens consoles with their saved statement, not the unsaved editor text.

Start page follows the later split design (hero panel, feature card, "Other connections", "Add a connection"); the Online chip is a TCP connect probe of direct connections, Cloud SQL shows "Not checked".

Not built, because the spec marks them "not designed yet" (needs a decision): connection failure display, Read-only and Production behaviour, open transaction on close, statement error display, large result paging, Explain on data-changing statements, creating objects, review wording for other statements, other plan findings.

Still to verify by hand in both themes: dark screens other than the shell and start page, keyboard navigation of menus and palette, Test button result text, in-row delete confirm, narrow-window wrap, timestamp fraction dimming.

## Connections dialog and colours (second Redesign file)

Built from `Postgres viewer UI screens - Redesign Olifant client (1).html`: sectioned dialog (Server, Sign-in, Encryption, Safety; Google Cloud, Sign-in, How it connects), pasted-URL fill-in (`form::parse_pg_url`), SSL dropdown with explanations, show/hide password, step-by-step test box, footer bar with "Unsaved changes", mascot rows in the list, 12 connection colours (stored indexes 0 to 4 keep their old meaning; 5 to 11 are new). The dialog now also opens over the start page.

Differences: the test box steps are worked out from the one result the engine reports (on failure the failing step is guessed from the message); the Cloud SQL project is a dropdown only when `gcloud projects list` works, otherwise a text field; dropdowns do not yet move with the arrow keys.
