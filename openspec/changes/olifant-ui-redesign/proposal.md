## Why

The app only follows the first redesign board in part. The owner's UI implementation spec (`docs/design/ui-implementation-spec.md`) lists every screen, state, shortcut and acceptance item, and a large share of them is missing or different: connections dialog, search palette, rename and drop dialogs, row menus, merged table tab, review panel, plan findings, overview sessions and more. The spec says it wins over the prototype, and the work is done only when its acceptance checklist is ticked in light and dark.

## What Changes

- Implement the whole spec in its build order: foundations, shared components, app shell, start page, connections dialog, Explorer tree, console, table tab, plan, overview pages, search palette, menus with Rename and Drop, shortcuts, and the three listed bugs.
- Bundle Inter and JetBrains Mono, and use the token tables for every colour.
- Add engine and catalog support the screens need: Rename and Drop statements through a second connection, server sessions and connection counts, uptime, roles with attributes and membership, per-database extensions, largest tables, structure (indexes, checks), plan findings with a fix.
- The nine points the spec marks "not designed yet" are not built. They are listed in `design.md` for the owner to decide.

## Capabilities

### New Capabilities
- `ui-redesign`: the visible behaviour of every Olifant screen, as fixed by the implementation spec.

### Modified Capabilities
None.

## Impact

- `olifant-app` (most of the work), `olifant-catalog` (queries, DDL statements), `olifant-engine` (admin statements, history entries), `olifant-plan` (findings).
- New bundled assets: fonts and icons.
- Docs: `docs/design/README.md` gets the verification record.
