## Context

`docs/design/ui-implementation-spec.md` is the authority; `docs/design/redesign-board.html` is the prototype it refers to. The app is GPUI with `gpui-component` widgets. `view.rs` is a 2200-line file; new screens go in their own modules under `view/`.

## Decisions

- **Components first.** `view/ui.rs` holds the shared components (buttons, segmented, pill, card, tile, badge, bar, banner, dialog, menu). Screens only compose them.
- **Tokens.** `theme.rs` holds the full palette (base, kind, type, connection colours) for both themes, and the chosen theme is stored in `settings.toml` next to `profiles.toml`.
- **Fonts.** Inter and JetBrains Mono (both OFL) are embedded and registered at start.
- **Admin statements.** Rename and Drop build their SQL in `olifant-catalog::admin` (pure, unit tested for quoting and every row of the spec's statement table). A request runs them on the active connection, or through a second connection to `postgres` for the database in use.
- **Verification.** Each task is checked in the running app against the board, in both themes, and the result is recorded in `docs/design/README.md`.

## Open points, not built (spec rule 5: stop and ask)

1. Connection failure display on a start page row and in the Connections dialog.
2. What Read-only and Production change in the app (the engine already refuses writes on read-only; only the checkboxes and a marker are built).
3. Closing a console with an open transaction, or switching back to Auto-commit.
4. How a failed statement shows in Result, Messages and History.
5. Paging of large results (the engine already pages; no new UI beyond what exists).
6. Explain on statements that change data.
7. Creating databases, schemas and tables (beyond the empty-schema starter statement).
8. Whether the review panel shows the exact statement with casts.
9. Plan findings other than stale statistics.

Where the engine already behaves in some way for one of these, that behaviour stays; nothing new is invented.

## Risks

- Size: this is the whole UI. Work is split into the tasks below, committed one by one.
- Dropping or renaming the database in use needs a second connection; verified on the fixture.
