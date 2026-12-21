# Olifant UI: implementation spec

Dec 19, 2026 · @Bogdan

## How to use this spec

This spec lists everything in the Olifant redesign that the app must implement, in build order. The work is done when every box in the acceptance checklist at the end is ticked in both the light and the dark theme.

The clickable prototype is the visual reference: [Olifant prototype](https://claude.ai/artifact/HasaEUYMWPMhueQWuW83fN#play-Redesign). The technical design is in [Postgres viewer: technical architecture](https://claude.ai/artifact/V7bMmJap9GnLMrousfttFq). Where this spec and the prototype disagree, this spec wins.

Rules for whoever implements it:

1. Build in section order. Foundations and shared components come first, because every screen uses them.
2. States count as much as the main view. Each screen lists its empty, busy, read-only and disabled states, and each one must be built.
3. Do not substitute the UI toolkit’s default theme for the tokens here. In particular, there are no black buttons anywhere.
4. Numbers shown in the prototype (sizes, uptime, sessions, row data) are sample values. Real values come from the server.
5. Where this spec says something is not designed yet, stop and ask. Do not invent it.
6. All sizes are in logical pixels. Bundle the Inter and JetBrains Mono fonts with the app.

## Foundations

Every color, size and font in the app comes from the tables below. Light is the default theme, dark is a full second theme, and the user’s choice is remembered.

### Base colors

| Token | Light | Dark | Used for |
| --- | --- | --- | --- |
| bg | #FFFFFF | #0E1118 | Content area, cards, inputs, menus, dialogs |
| surface | #F4F6FB | #141824 | Title bar, Explorer, tab strip, table headers, start and overview page background |
| raised | #E8ECF5 | #1E2433 | Hover fill, segmented control track, bar track |
| line | #DCE1EC | #272E3F | Borders |
| line-soft | #EBEEF5 | #1B2130 | Grid lines inside tables, menu separators |
| text | #1B1F27 | #E4E7EC | Main text |
| text-2 | #545D6C | #A6AEBD | Labels, secondary text |
| text-3 | #626B7A | #8C95A6 | Hints, row numbers, placeholders, NULL |
| accent | #2563EB | #6AA7FF | Primary button, selection ring, links, SQL keywords |
| on-accent | #FFFFFF | #0E1014 | Text on accent and on red buttons |
| selection | rgba(37,99,235,0.12) | rgba(106,167,255,0.18) | Selected tree row, menu hover, info banners |
| green | #177A3E | #62D08B | Success, “connected”, SQL strings, text type labels |
| green-bg | rgba(23,122,62,0.10) | rgba(98,208,139,0.12) | New row, success banner |
| amber | #8A5A00 | #F2B759 | Unsaved dot, pending pill, SQL numbers, bad estimates |
| amber-bg | rgba(230,160,0,0.20) | rgba(242,183,89,0.18) | Edited cell, pending pill, plan finding |
| red | #C4332B | #FF8080 | Destructive actions and errors |
| purple | #7A3EC8 | #C59BFF | SQL function names, enum and other types |
| scrim | rgba(20,24,40,0.38) | rgba(0,0,0,0.55) | Behind dialogs and the search palette |

Dialog and menu shadow: `0 16px 48px` in rgba(20,24,40,0.22) for light and rgba(0,0,0,0.55) for dark.

### Object kind colors

Each kind of object has one icon color, used in the Explorer, tabs, search, overview tables and the active tab’s top line.

| Kind | Light | Dark |
| --- | --- | --- |
| Database | #0891B2 | #4FD1E8 |
| Schema, primary-key column | #C76A00 | #F2B759 |
| Table, foreign table | #2563EB | #6AA7FF |
| View, materialized view, plan | #7C3AED | #B794FF |
| Function, procedure, console | #0E9F6E | #4ADE9A |
| Sequence, extension | #EA580C | #FB923C |
| Type, role | #DB2777 | #F472B6 |
| Server | The connection color | The connection color |

### Data type colors

| Type family | Light | Dark | Where |
| --- | --- | --- | --- |
| Numbers (int, numeric, float, serial) | #1D4ED8 | #8AB8FF | Type label and cell text |
| Dates and times | #0F766E | #5EEAD4 | Type label and cell text |
| Text (text, varchar, char) | green | green | Type label only. Cell text stays in the main text color |
| Everything else (enum, jsonb and so on) | purple | purple | Type label and cell text |
| NULL | text-3, italic | text-3, italic | Cell text |

### Connection colors

Each saved connection has one of five colors. It tints the window’s top edge and status bar and colors the connection’s badge.

| Name | Light | Dark |
| --- | --- | --- |
| Teal | #0E9F6E | #34D399 |
| Blue | #2563EB | #6AA7FF |
| Violet | #7C3AED | #A78BFA |
| Amber | #D97706 | #FBBF24 |
| Red | #DC2626 | #F87171 |

### Type

- Interface text: Inter, 13 px, line height 1.4, weights 400, 500 and 600.
- SQL, identifiers in tables and all data cells: JetBrains Mono, 12.5 px. Editor line height is 22 px.
- Numbers use tabular figures everywhere, so columns line up.
- Section labels: 12 px, weight 600, text-2. Hints and type labels: 11 to 12 px.

### Sizes

| Element | Size |
| --- | --- |
| Title bar | 44 px minimum, plus a 3 px colored strip on its top edge |
| Tab strip | 34 px |
| Buttons, toolbar controls | 28 px high |
| Explorer row | 26 px high, 12 px indent per level |
| Grid row | 28 px |
| Status bar | 26 px |
| Explorer width | 280 px |
| Icon | 14 px, or 18 px inside a badge |
| Corner radius | 5 tree rows, 6 buttons and inputs, 7 segmented control, 8 banners, 9 menus and badges, 10 cards, 12 dialogs |

### Icons

Icons are single-color line icons on a 24 px grid with a 1.75 px stroke and round ends. The set: chevron right and down, server, database, schema (folder), table, view (eye), function, sequence (hash), type (braces), key, role (person), extension (box), console, plan, search, play, plus, close, clock, sun, moon, refresh, filter, wand, export, copy, warning, check, trash, pencil, cloud, more (three dots).

## Shared components

Every screen is assembled from the components below. Build them once and reuse them.

### Buttons

All buttons are 28 px high with a 6 px radius, 9 px side padding and a 6 px gap between a 14 px icon and the label.

| Variant | Look | Use |
| --- | --- | --- |
| Ghost | No border, no fill, text-2. Hover: raised fill, main text color | Most toolbar actions |
| Outline | 1 px line border, main text color | Secondary actions such as Cancel, Save, New connection |
| Primary | Accent fill, on-accent text, weight 600 | The one main action of a screen or dialog |
| Danger | Red fill, on-accent text, weight 600 | Only the confirm button of a Drop dialog |
| Icon-only | 28 by 28 px ghost button with an accessible name | Refresh, copy, export, add, delete |
| Disabled | 45% opacity, not-allowed cursor | Any variant that cannot be used yet |

A view shows at most one primary button. A dialog on top of it may have its own.

### Other components

| Component | Spec |
| --- | --- |
| Segmented control | Track in raised with 2 px padding and 7 px radius. Options 24 px high. The active option has a bg fill, accent text, weight 500 and a small shadow |
| Pill | 22 px high, fully rounded, 12 px text at weight 500. Amber pill: amber text on amber-bg. Neutral pill: text-2 on raised |
| Card | bg fill, 1 px line border, 10 px radius |
| Tile | A card with a 3 px colored top edge. Label in 12 px text-2, value in 20 px weight 600, one line of 12 px text-3 below, and an optional 6 px bar |
| Badge | 36 px square with 9 px radius. Fill is 16% of its color over bg. An 18 px icon in the full color |
| Bar | 6 px high, 3 px radius, raised track, accent fill |
| Text input | 30 px high, 6 px radius, 1 px line border, bg fill. Label above it in 12 px text-2 at weight 500 |
| Shortcut hint | 11 px text-3 in a 1 px bordered box with 4 px radius |
| Info banner | Selection fill, 8 px radius, 9 by 12 px padding |
| Dialog | bg fill, 1 px line border, 12 px radius, shadow, over the scrim |

### Tables and grids

The same table style is used for query results, table data, structure lists, the plan and the overview pages.

- Rows are 28 px high with 12 px side padding in each cell, and text never wraps.
- The header row has a surface fill, weight 500 in Inter, and a line-colored bottom border.
- Cells are separated by 1 px line-soft borders. Hovering a row gives it a surface fill.
- Numbers and their column headers are right-aligned.
- Query results and table data always span the full width of the pane. An empty last column takes up the spare width.
- Tables on the structure and overview pages sit inside a card.

## App shell

A connected window has four fixed parts: a title bar on top, the Explorer on the left, a tab strip with its content on the right, and a status bar under the content.

### Title bar

- Surface fill, 1 px line border below, and a 3 px strip on the top edge in the connection color. The strip uses the line color when nothing is connected.
- Left: the Olifant icon at 24 px, then the connection switcher. The switcher is an outline button holding an 8 px dot in the connection color, the connection name at weight 500, the current database name in text-3, and a chevron. It opens the Connections dialog.
- Center: the search button, up to 440 px wide, with a bg fill, a search icon, the text “Search tables, columns and commands” in text-3, and a ⌘K hint on the right. It opens the search palette.
- Right: the theme button, a ghost button showing a moon and “Dark” in the light theme, and a sun and “Light” in the dark theme.
- On the start page the title bar shows only the icon, the word “Olifant” at 14 px weight 600, and the theme button.

### Explorer panel

- 280 px wide, surface fill, 1 px line border on the right, 8 px padding.
- Header row: “EXPLORER” in 11 px weight 600 text-2 with 0.05em letter spacing, then two icon buttons on the right: Refresh and New console.
- The tree itself is specified in the Explorer tree section.

### Tab strip

- 34 px high, surface fill, 1 px line border below. Tabs are as wide as their content and separated by 1 px line borders.
- Each tab holds a kind icon in its kind color, the label, an optional 7 px amber dot, and a 20 px close button.
- The amber dot shows when a table tab has unsaved edits or a console has an open transaction.
- The active tab has a bg fill, main text color and a 2 px line along its top edge. That line uses the tab’s kind color, and tables use the accent.
- A plus button after the last tab opens a new console.
- When tabs do not fit, the strip scrolls sideways with no visible scrollbar, and the active tab is always scrolled into view.
- Closing the active tab activates its neighbor.
- With no tabs open, the content area shows “Nothing open”, the line “Pick a table in the Explorer, or start a console.”, a primary New console button and an outline Search button.

### Status bar

- 26 px high, 12 px text-2, 1 px line border on top. Its fill is 14% of the connection color over surface.
- Left to right: a 7 px dot in the connection color with the server version, the host and port in text-3, then the result of the last action. Examples: “Statement finished in 3 ms”, “3 changes committed in 4 ms”, “Renamed table to clients”.
- Right: a count for the current tab (“8 rows”, “4 of 8 rows”, “15 objects”, “6 nodes”), then the transaction state: “Auto-commit”, “Manual commit”, or “Transaction open” in amber.

### Production connections

A connection marked Production is shown by a thin frame around the whole window and by a red Run button at the moment a statement would make changes. There is no full-width banner and no “PRODUCTION” badge in the toolbar; remove both from the current build.

| Where | What it shows | Details |
| --- | --- | --- |
| Window | A 2 px frame in the red token around the whole window content | Drawn above everything, including dialogs and the scrim, and it takes no layout space. The 3 px strip at the top of the title bar is red too, whatever the connection color is. |
| Connection switcher | A “Production” tag after the database name | 18 px high, 4 px radius, red at 14% as fill, red text, 11 px at weight 600, with an 11 px shield icon. A read-only connection adds a neutral “Read-only” tag with a lock icon (raised fill, text-2). |
| Status bar | A solid red block at the left end reading “Production” | Full height of the bar, accent-fg text, 11.5 px at weight 600, shield icon. The rest of the bar keeps its normal content. |
| Console toolbar | A guard chip at the right, before the line count | Reads “Asks before changes”. While the editor holds a statement that makes changes it reads “Makes changes: asks before it runs” on a stronger red tint. |
| Run button | Stays blue “Run” for statements that only read | For a statement that makes changes it becomes a filled red button labelled “Run on production…”. The shortcut is unchanged. |
| Review and submit panel | The Submit button reads “Submit to production” and is filled red | The panel already shows the SQL, so it does not ask a second time. |

A statement makes changes when it is anything other than a plain read: insert, update, delete, merge, truncate, any DDL, grant or revoke, call, do, copy, vacuum, reindex and refresh. Decide this from the parsed statement, not from the first word, so that a `with` query that modifies data and a function call in a `select` are treated as the server would treat them where that can be known.

### Confirming a statement on production

- Pressing Run on a statement that makes changes opens a confirmation, up to 520 px wide, over the scrim.
- Header: the connection’s emblem at 38 px, the title “Run this on production?”, the connection and database names under it in text-2, and the Production tag at the right.
- Body: the exact statement in a mono box that scrolls after about nine lines, then one sentence. With auto-commit: “This statement makes changes. Auto-commit is on, so they take effect at once.” In a manual transaction: “This statement makes changes. It runs inside your transaction, and nothing is final until you commit.”
- Buttons: Cancel (ghost) and “Run on production” (filled red, with the play icon). Focus starts on Cancel. Esc cancels. Enter does not confirm unless the red button has focus.
- Rename and Drop from the menus already show their statement and need no second confirmation.
- On a read-only connection nothing is asked: the Run button is dimmed for a statement that makes changes, the guard chip reads “Read-only: this statement will not be sent”, and pressing Run shows “Read-only connection: the statement was not sent.” in the status bar.

Done when:

- [ ] The yellow banner and the toolbar badge are gone, and the window has the red frame instead
- [ ] The switcher tag and the status bar block appear only on a Production connection
- [ ] Run turns red only while the statement would make changes, and asks before it runs
- [ ] Submit in the review panel reads “Submit to production”
- [ ] All of it is correct in the dark theme, where the red token is the lighter red

## Start page

The app opens on the start page, and returns to it after Disconnect. It replaces the Explorer and tabs entirely and has a surface background.

### Layout

Two columns are centered in the window with 52 px above them: a 620 px left column and a 320 px right column, 32 px apart. On a narrow window the right column wraps below the left.

### Left column

1. Heading “Connect to a database” in 20 px weight 600. Below it in text-2: “Pick a saved connection, or create a new one.” With no saved connections it reads “Create your first connection to get started.”
2. A row with a filter box and an outline New connection button with a plus icon. Both are 32 px high with a bg fill. The filter box has a search icon and the placeholder “Filter connections”. It filters the list as you type, by name, host, port and database.
3. The connection list, in one card, most recently used first.
4. The Google Cloud SQL card.

### Connection row

- A badge in the connection’s color with a database icon.
- The name in 14 px weight 600. Under it, `host:port · database` in 12 px mono text-3. A Cloud SQL connection shows `Cloud SQL · database`.
- Right-aligned in 12 px text-3: the server version once it is known, and “Used 4 min ago” or “Never used”.
- Three icon buttons: Edit (pencil), Duplicate (copy) and Delete (trash).
- A Connect button. It is primary on the first row and outline on every other row.
- Clicking the name area also connects.

### Row states

| State | What the row shows |
| --- | --- |
| Connecting | The buttons are replaced by a pill with a spinner and “Connecting…”, in accent on the selection fill |
| Confirm delete | The buttons, version and last-used text are replaced by “Delete this connection?”, an outline Delete button with red text, and a ghost Cancel button |
| After Duplicate | A copy appears directly below, named “\<name> copy”, marked “Never used” |
| After Edit | The Connections dialog opens on that connection |
| Filter matches nothing | The card shows “No connections match that filter.” |
| No saved connections | The card shows “No saved connections yet.” |

### Google Cloud SQL card

A card with a cloud badge in the database color, the title “Google Cloud SQL”, the line “Add an instance with your gcloud sign-in. No proxy to run.”, and an outline Add instance button. The button opens the Connections dialog on a new connection with the Cloud SQL form selected.

### Right column

- “Jump back in”: a card listing the most recent consoles, tables and plans. Each line has the kind icon, the name in mono, and “\<connection> · 4 min ago” in text-3. Clicking a line connects and opens that tab. When empty it reads “Recent consoles and tables show up here.”
- “Shortcuts”: Enter connects to the first connection, ⌘N opens a new connection, ⌘F focuses the filter.

### Footer

A 26 px bar with a grey dot and “Not connected” on the left, and “2 saved connections” on the right.

## Connections dialog

One dialog creates, edits, tests and switches connections. It replaces the separate full-page “New connection” form in the current build. It opens from the connection switcher, from Edit or an add tile on the start page, and from ⌘N.

### Layout

The dialog is about 960 px wide over the scrim, with a 270 px left pane and a form pane. It has the dialog shadow and an 8 px radius. Long forms scroll inside the form pane; the button row stays in view.

- Left pane, surface fill: the title “Connections” with the count in text-3, then one row per saved connection. A row holds the 28 px elephant emblem in the connection color, the name at weight 500 (one line, ellipsis), and the address in mono text-2. The open connection shows a small “connected” chip.
- The selected row has the bg fill and a 2 px accent inset frame. Rows have no colored side stripe.
- Under the rows: a dashed-outline row “+ New connection” with the ⌘N key hint. It is selected while a new connection is being written.
- Form pane, top: the identity row. A 56 px emblem that follows the chosen color, with the eye open once a test or a connection has succeeded. Then a small label (“New connection”, or “Name” for a saved one) with the type chip beside it, and the Name input with the placeholder “Name, for example: staging”. At the right, the 12 connection colors as 18 px round swatches in a 6 × 2 grid; the chosen one has a 2 px ring.
- Type: a segmented control, Direct or Google Cloud SQL, shown for new connections only. A saved connection shows its type as a chip and cannot change type.
- Form body: two columns that fall to one column when the pane is narrower than about 620 px. Section labels are 11 px, uppercase, text-3.

### Direct form

| Section | Fields | Notes |
| --- | --- | --- |
| Server | Paste a connection URL (new connections only), Host with Port, Database | A pasted `postgres://` URL fills host, port, database, user and SSL mode. Any password in it is removed from the field and goes to the keychain. Defaults: localhost, 5432, postgres. |
| Sign-in | User, Password with a show or hide button, “Save password in keychain” (checked) | For a saved connection the password placeholder reads “Saved in keychain”. |
| Encryption | SSL mode (custom dropdown), then one sentence explaining the chosen mode; Certificates, collapsed | Options: verify-full, require, prefer, disable, each with a detail line. New connections default to verify-full. |
| Safety | Read-only, Production | Each is a checkbox with a title at weight 500 and a 12 px explanation in text-2. |

### Cloud SQL form

| Field | Control | Notes |
| --- | --- | --- |
| Google account | Segmented: gcloud sign-in, Service-account key | gcloud sign-in shows a green box “Signed in to gcloud as \<email>” with a Switch button. Service-account key shows a Key file path input (mono) with a Browse… button and the hint “Olifant saves the path to this file, never the key inside it.” |
| Instance | Project dropdown, then Instance dropdown | A project option shows its instance count. An instance option shows region and version. Instance is disabled and reads “Choose a project first” until a project is chosen. After a choice, two chips show the region (mono) and the server version. |
| Type it in instead | Text link at the right of the Instance label | Swaps the two dropdowns for text inputs: Project, then Instance and Region side by side. Values carry over. Hint: “For accounts that are not allowed to list projects or instances.” The link then reads “Pick from a list”. |
| Database | Text input, mono | Default postgres. |
| Log in with | Segmented: Google account (IAM), Database user |  |
| Database user, IAM | Text input, mono | Prefilled with the gcloud email, or with the service account name without `.gserviceaccount.com`. Hint under it says which, and that no password is stored. |
| Database user, password | User, Password with show or hide, keychain checkbox | Shown only for Database user. |
| Network path | Custom dropdown: Public IP, Private IP, Private Service Connect | Each option has a detail line. One sentence under the field explains the chosen path. Default Public IP. |
| How it connects | Static text | “Encrypted with a short-lived certificate on every path, with no proxy to run. Your account needs the Cloud SQL Client role, and Cloud SQL Instance User for IAM login.” |
| Safety | Read-only, Production | Same as the Direct form. |

Test connection and Connect are enabled once a project and an instance are set, plus a region when typed in, plus a key file when Service-account key is chosen.

### Form controls, light and dark

Every control takes its colors from the tokens, so it changes with the theme. The current build keeps white inputs, white secondary buttons and dark checkbox labels in the dark theme; all three are wrong.

| Control | Fill | Border | Text |
| --- | --- | --- | --- |
| Text input, dropdown trigger | bg | 1 px line, 6 px radius, 30 px high | text; placeholder text-3 |
| Input or dropdown with focus | bg | 1 px accent plus a 3 px sel ring | text |
| Field label | none | none | 12 px, weight 500, text-2 |
| Segmented control | raised track; the chosen segment has the bg fill | none | text-2; chosen segment accent, weight 500 |
| Primary button (Connect) | accent | none | accent-fg |
| Outline button (Save, Test connection, Browse…) | transparent; raised on hover | 1 px line | text |
| Ghost button (Cancel) | transparent; raised on hover | none | text-2 |
| Checkbox | accent when checked | browser default tinted with accent | label in text, explanation in text-2 |
| Dropdown list | bg, dialog shadow, 8 px radius | 1 px line | option name in text, detail line in text-3, check on the chosen option |

No control uses a hard-coded white or black. Destructive actions (Delete on the start page) are a ghost icon button that asks for confirmation, not a filled red button.

### Test result and button row

- Test connection shows a result box above the button row with four steps. Direct: Reach server, Encrypt, Sign in, Read version. Cloud SQL: Google sign-in, Find instance, Encrypt, Sign in.
- While it runs, the first step shows a spinner and the rest are text-3. On success the box turns to the green tint, every step has a check, and the server version is shown. On failure the box shows the failed step in red with the server’s message, and the later steps stay text-3.
- Any change to the form clears the result.
- Button row, above a 1 px line: at the left, Disconnect when this connection is open, and “Unsaved changes” in amber when a saved connection was edited. At the right: Test connection (outline), Cancel (ghost), Save (outline), Connect (primary). Connect saves first.

## Explorer tree

The tree shows the server at the top, with Databases and Roles beneath it. Extensions sit under each database, because Postgres installs them per database.

### Structure

```
<connection name>                 server
  Databases  3
    <database>  connected
      <schema>
        Tables  3
          <table>  partitioned
            <column>  type
        Views  1
        Materialized views  1
        Foreign tables  1
        Functions  2
        Procedures  1
        Sequences  3
        Types  3
      Extensions  3
        <extension>  version
    <other database>
  Roles  3
    <role>
```

A group (Tables, Views and so on) appears only when it holds at least one object. Its count updates whenever objects are created, dropped or refreshed.

### Row anatomy

- Left to right: a 14 px chevron on rows that can expand, the kind icon in its kind color, the label, and right-aligned detail in 11 px text-3.
- The detail is the count on a group, “connected” on a connected database, a tag such as “partitioned” on a table, and the version on an extension.
- A column’s detail is its type in mono, colored by type family. A primary-key column shows a key icon in place of the chevron space.
- Group rows have no icon and use text-2. The server row uses weight 600.
- Rows are 26 px high with 5 px radius and indent 12 px per level. Hover gives a raised fill. The row whose tab is active has the selection fill across the full width of the panel.
- An expanded item with nothing inside shows one italic text-3 line: “empty”. A database that is not connected shows “not connected”.

### Clicking

| Row | Click |
| --- | --- |
| Server, database, schema | Opens its overview tab and expands the row. Clicking it again while its tab is active collapses it |
| Table, view, materialized view, foreign table | Opens its tab on Data and expands its columns. Clicking it again while active collapses it |
| Function, procedure, sequence, type | Opens its tab, which shows DDL only |
| Column | Opens its table’s tab on Structure |
| Role | Opens the server overview |
| Extension | Opens its database’s overview |
| Group | Expands or collapses |
| Chevron on any row | Expands or collapses without opening a tab |

### Row actions

- Right-clicking a row opens its menu. The menus are specified in the section on right-click menus.
- Hovering a row shows a 22 px button with three dots at its right edge, in place of the detail text. It opens the same menu, so the actions are reachable without a right click.
- While a row’s menu is open, the row has a 1 px accent outline.
- The Refresh button in the Explorer header reloads the tree from the server.

## Console tab

A console has a toolbar, the SQL editor, a results strip, and the result area, stacked in that order. Tabs are named “Console 1”, “Console 2” and so on, with a console icon.

### Toolbar

Left to right, with 5 px above and below and a 1 px line border under the row:

1. Run: the screen’s primary button, with a play icon and a “⌘↵” hint inside it.
2. Explain: ghost, plan icon in the view color. It opens the plan for the current statement in a Plan tab.
3. Format: ghost, wand icon in the type color. It formats the statement.
4. A 1 px divider, 18 px tall.
5. A segmented control: Auto-commit and Manual.
6. Only while a transaction is open: an amber “Transaction open” pill, an outline Commit button with a check icon, and a ghost Roll back button.
7. Right-aligned in text-3: the line count, such as “7 lines”.

### Editor

- JetBrains Mono 12.5 px with 22 px lines and 10 px padding above and below.
- A 40 px line-number gutter, right-aligned, in text-3.
- Syntax colors: keywords accent, strings green, numbers amber, function names purple, comments text-3.
- At least eight lines tall, with a 1 px line border below.
- Empty placeholder: “Type SQL here, for example: select \* from sales.customers”.
- Format produces lowercase keywords with each main clause (from, where, join, group by, order by, limit) on its own line.

### Results strip

A surface-filled row with a 1 px line border below. On the left are three ghost buttons, Result, Messages and History (with a clock icon). The active one has the raised fill. On the right are the summary in text-3, such as “8 rows · 3 ms”, then icon buttons for Copy result and Export result.

### Result

- The grid follows the shared table rules and spans the full width of the pane.
- Each header shows the column name at weight 500 followed by its type in 11 px, colored by type family.
- The first column holds row numbers in text-3, right-aligned.
- Cell text is colored by type family. In timestamps, the fractional seconds and time zone are dimmed to text-3.
- Before the first run, the area shows a console icon, “Results appear here”, and four hints: ⌘↵ Run statement, ⌘E Explain, ⌘K Search, ⌘T New console.
- After a statement that returns no rows it shows “Statement ran. It returns no rows.”

### Messages

Server output in mono text-2, for example “SELECT 8” and “Statement finished in 3 ms.” Before the first run it reads “Nothing run yet.”

### History

- One line per statement, newest first: a 7 px status dot, the statement on a single line in mono (cut with an ellipsis), and on the right its age, duration and row count, such as “4 min ago · 2 ms · 8 rows”.
- Clicking a line loads that statement into the editor.
- History also records statements Olifant runs for the user: submitted edits, renames and drops.

### Transactions

- Auto-commit is the default. Each statement commits on its own.
- In Manual, the first statement opens a transaction. The pill, Commit and Roll back appear, the tab shows the amber dot, and the status bar reads “Transaction open”.
- Commit and Roll back end the transaction and report the result in the status bar.

## Table tab

Each table, view or other object opens in one tab, with Data, Structure and DDL as views inside it. There are no separate Overview, DDL or data tabs for the same object.

The tab’s toolbar starts with a Data, Structure and DDL segmented control. Functions, procedures, sequences and types have no columns, so their tab shows DDL only and has no segmented control.

### Data toolbar

After the segmented control, left to right:

1. The filter box, which takes the spare width. It has a filter icon, the placeholder “Filter: text, or column = value, then Enter”, an Enter hint, and a clear button while a filter is applied.
2. Add row: icon button, plus icon in the function color.
3. Delete selected row: icon button, trash icon in red.
4. Set NULL: ghost button.
5. Only while there are unsaved changes: an amber pill such as “2 edited · 1 new · 1 deleted”, a ghost Revert button, and the primary Review and submit button.

The filter is applied on Enter. Plain text matches rows containing it in any column. `column operator value` filters one column, with the operators =, !=, <>, >, <, >=, <=, like and ilike.

### Data grid

The grid follows the result grid rules, with these additions:

| Action | Behavior |
| --- | --- |
| Click a column header | Sorts ascending, then descending, then unsorted. An amber arrow after the type shows the direction |
| Click a cell | Selects it with a 2 px accent ring inside the cell |
| Click the selected cell | Starts editing in place, with the text selected and a 2 px accent outline |
| Enter, or clicking away | Keeps the change |
| Esc | Cancels the edit |
| Empty text | Stored as NULL |
| Set NULL | Sets the selected cell to NULL |
| Add row | Adds a row at the bottom and starts editing its first editable cell |
| Delete selected row | Marks the row for deletion. Doing it again restores the row. A new, unsaved row is removed outright |

- An edited cell has the amber-bg fill. Changing it back to its original value removes the mark.
- A new row has the green-bg fill. Its unset cells read “default” or “NULL” in italic text-3.
- A row marked for deletion is struck through in text-3.
- Identity primary-key cells cannot be edited.
- Under the grid, in 12 px text-3: “Click a cell to select it. Click it again to edit, Enter to keep the change, Esc to cancel.”
- The tab shows the amber dot while there are unsaved changes.

### Review and submit

Nothing is written to the database until the user reviews and submits.

- Review and submit opens a panel directly under the toolbar and above the grid, with a surface fill.
- Left: the title “Review 3 changes to sales.customers” at weight 600, and a bordered box with the statements, formatted and syntax-colored.
- Right: “Runs in one transaction. If a row changed since you loaded it, nothing is saved.”, a primary Submit button with a check icon, and an outline Keep editing button.
- Submit runs all statements in one transaction. Each update or delete must affect exactly one row. If any does not, everything is rolled back and nothing is saved.
- On success the grid reloads, the marks clear, the status bar reads “3 changes committed in 4 ms”, and History gets an entry.
- Revert discards all unsaved changes.

The statements take these forms:

```sql
update sales.customers
   set full_name = 'Ann Lee'
 where id = 1
   and full_name is not distinct from 'Ann';

delete from sales.customers
 where id = 2;

insert into sales.customers (email, full_name)
values ('ida@example.com', 'Ida Berg')
returning *;
```

An update matches on the primary key plus the original value of every changed column. An insert lists only the columns the user filled in, or uses `default values` when none were.

### Read-only and empty states

| Case | What shows |
| --- | --- |
| Table without a primary key | No Add, Delete or Set NULL. A surface banner under the toolbar: “Read-only: this table has no primary key, so rows cannot be matched safely.” |
| View, materialized view, foreign table | No Add, Delete or Set NULL. Banner: “Read-only: a view cannot be edited here.”, naming the object’s kind |
| No rows | “No rows yet” and “Use the plus button to add the first row.” |
| Filter matches nothing | “No rows match this filter” and “Clear the filter to see all 8 rows.” |

### Structure

- Header: an 18 px table icon in the table color, the qualified name in 16 px mono weight 500, a neutral pill with the kind (“table”, or “table, partitioned”), and the table’s comment in text-3.
- Left, about three fifths of the width: “Columns · 4” over a table with Name, Type (colored by family), Default, and Key. Key shows “PK” or “unique” in amber.
- Right: “Indexes · 2” over a table with Name, Columns and Kind (for example “unique btree”). With no indexes it reads “No indexes.”
- Under the indexes, when the table has check constraints: “Checks” over a table with Name and Rule.
- Index definitions are never shown as raw `CREATE INDEX` text here.

### DDL

The object’s definition, read-only, in mono with line numbers and syntax colors. The toolbar shows a ghost Copy button and an outline Open in console button, which opens a new console holding the DDL.

## Plan tab

The plan tab shows three headline numbers, at most one finding in plain language, and the plan as a table. Explain in a console opens it, named “Plan · Console 1”, with a plan icon.

### Header

- Three numbers side by side, each with a 3 px colored rule on its left: Execution time (table color), Planning time (view color), and Nodes (function color). The value is 17 px weight 600 with a 12 px text-2 label under it.
- Beside them, one finding banner at most. The app picks the single most useful finding instead of marking every node with a warning.
- A finding has an amber-bg fill and 8 px radius, a warning icon, one sentence in the main text color, and an outline button for the fix.
- Example: “The planner expected hundreds of rows on every step and got 8 or fewer. These tables have probably never been analyzed.” with a Run ANALYZE button.
- After the fix runs, the banner turns to the green-bg fill with a check icon: “Statistics are up to date. Estimates now match the rows returned.” The Estimated column updates.

### Plan toolbar

A Tree and Text segmented control on the left. On the right, a ghost Copy button and a ghost Open SQL button that returns to the console.

### Tree view

The plan is a table with these columns:

| Column | Content |
| --- | --- |
| Node | Tree connectors in text-3, an 8 px square marker colored by node family, and the node name as a button |
| Self time | Right-aligned, in ms |
| Share of run | A 6 px bar and a percentage. The bar is orange (the sequence color) at 30% or more, and accent below that |
| Rows | Right-aligned, rows actually returned |
| Estimated | Right-aligned. Amber when the estimate is off by ten times or more |

- Marker colors by node family: sort and aggregate use the table color, joins the view color, scans the function color, hash the schema color.
- There is no Loops column. Loops appears in the node details.
- Clicking a node selects it, with the selection fill and accent text on its name.

### Node details

A 280 px panel on the right with a surface fill and a 1 px line border on its left. It shows the selected node’s name in mono and its properties as label and value pairs: Loops, Sort key, Method, Memory, Join type, Condition, Relation, Buffers, and whatever else the node reports.

### Text view

The plan as Postgres prints it, in mono.

## Overview pages

The server, each database and each schema have an overview tab that answers what is inside and how big it is. All three use one layout.

### Shared layout

- The page has a surface background and 18 px by 20 px padding, with 18 px between blocks.
- Header: a badge with the kind icon, the name in 18 px weight 600, a neutral pill with the kind (“server”, “database”, “schema”), and “connected” in green where it applies. Under the name is one line of facts in text-2. Action buttons sit on the right as outline buttons with a bg fill.
- A row of four tiles, each with a different colored top edge.
- Sections, each a 12 px weight 600 text-2 title with its count (“Databases · 3”) over a table in a card.
- In every table the first column is the name with its kind icon, at weight 500. Clicking a name opens that item. Right-clicking a row opens the same menu as in the Explorer.
- Size columns show the value right-aligned in a fixed width, followed by a 90 px bar scaled to the largest value in that table.
- The tab is named after the item and uses its kind icon and color.

### Server overview

| Part | Content | Source |
| --- | --- | --- |
| Fact line | Server version, host and port, “signed in as \<role>” | `version()`, the connection, `current_user` |
| Tile: Databases | Count, and total size below | `pg_database`, `pg_database_size()` |
| Tile: Connections | “3 of 100” with a bar, and “max\_connections is 100” below | `pg_stat_activity`, `max_connections` |
| Tile: Uptime | “3 d 4 h”, and the start time below | `pg_postmaster_start_time()` |
| Tile: Roles | Count, and the number of superusers below | `pg_roles` |
| Section: Databases | Name (with “connected” in green), Owner, Encoding, Connections, Size | `pg_database`, `pg_stat_activity` |
| Section: Roles | Name, Attributes (“superuser, login, create db”), Member of | `pg_roles`, `pg_auth_members` |
| Section: Sessions | PID, User, Database, State (“active” in green, others in text-3), Last query | `pg_stat_activity` |

Action: New console.

### Database overview

| Part | Content | Source |
| --- | --- | --- |
| Fact line | “Owner \<role> · \<encoding> · on \<connection name>” | `pg_database` |
| Tile: Size | Database size, “Including system catalogs” below | `pg_database_size()` |
| Tile: Schemas | Count, and how many are empty | `pg_namespace` |
| Tile: Tables | Count, and total rows below | `pg_class` |
| Tile: Connections | Count, “To this database” below | `pg_stat_activity` |
| Section: Schemas | Name, Owner, Tables, Views, Routines, Size | `pg_namespace`, `pg_class`, `pg_proc` |
| Section: Largest tables | Qualified name, Rows, Size. The five largest | `pg_class.reltuples`, `pg_total_relation_size()` |
| Section: Extensions | Name, Version, Schema, What it adds | `pg_extension`, `pg_available_extensions` |

Action: New console.

A database the window has no connection to shows only the Size and Connections tiles and an info banner: “Postgres needs a separate connection for each database. Connect to browse \<name>.” with a primary Connect button. After connecting, the full page appears and the Explorer marks the database “connected”.

### Schema overview

| Part | Content | Source |
| --- | --- | --- |
| Fact line | “In database \<name> · owner \<role>” | `pg_namespace` |
| Tile: Tables | Count, and total rows below | `pg_class` |
| Tile: Views | Count, “Including materialized” below | `pg_class` |
| Tile: Routines | Count, “Functions and procedures” below | `pg_proc` |
| Tile: Size | Total size, “Tables and indexes” below | `pg_total_relation_size()` |
| Kind filter | A segmented control with a count on each option: All, Tables, Views, Foreign tables, Routines, Sequences, Types. Only kinds that exist are listed, and the filter is hidden when the schema holds a single kind |  |
| Section: Objects | Name, Kind, Rows, Size, Details | `pg_class`, `pg_proc`, `pg_type` |

- Kind reads “table”, “table, partitioned”, “view”, “materialized view”, “foreign table”, “function”, “procedure”, “sequence” or “type”.
- Details reads “4 columns” plus the comment for tables and views, “returns numeric” for functions, and “enum”, “domain” or “composite” for types.
- Picking a kind in the filter renames the section to that kind and lists only those objects.

Action: New console here, which opens a console starting with `set search_path to <schema>;`.

### Empty schema

A schema with no objects shows the header and, in place of tiles and tables, one centered card: a schema icon, “\<name> has no objects yet”, “Create a table, or run your migration in a console.”, and an outline Create a table button. The button opens a console holding a starter `create table` statement for that schema.

## Search and commands palette

One palette finds objects and runs commands. It opens from the search button in the title bar and from ⌘K.

- A panel up to 580 px wide, 72 px from the top of the window, over the scrim, with 12 px radius.
- Top row: a search icon, a 14 px input with the placeholder “Search tables, columns and commands”, and a close button. The input has focus when the palette opens.
- “OBJECTS” section: each line has the kind icon, the object’s name in mono, and “\<schema> · \<kind>” in text-3 on the right. Choosing one opens its tab.
- “COMMANDS” section: each line has a chevron in accent, the command name, and its shortcut on the right.
- Section labels are 11 px weight 600 text-2 with 0.05em letter spacing.
- Typing filters both sections. Object matching is fuzzy on the qualified name. With an empty query the palette shows a few recent objects and every command.
- When nothing matches: “Nothing matches that search.”
- Up and Down move through the lines, Enter runs the highlighted one, and Esc or a click outside closes the palette.

| Command | Shortcut |
| --- | --- |
| New console | ⌘T |
| Explain current statement | ⌘E |
| Switch theme | ⌘⇧L |
| Connections | ⌘O |
| Disconnect | ⌘⇧D |

## Right-click menus, Rename and Drop

Every item in the Explorer has a menu, and so does every row in the overview tables. Rename and Drop each open a dialog that shows the exact statement before anything runs.

### Menu look and behavior

- A bg panel at least 216 px wide with 9 px radius, 5 px padding, a 1 px line border and the shadow.
- First line: the item’s name in mono weight 500 and its kind in text-3, with a line-soft border below. This confirms what the menu acts on.
- Items are 28 px high with 6 px radius. Hover and keyboard focus give the selection fill.
- Groups of items are separated by a 1 px line-soft rule.
- A destructive item is red, comes last, and has its own group.
- A disabled item is text-3 and carries a short reason on its right, such as “signed in”.
- A shortcut, when there is one, is shown on the right in 11 px text-3.
- The menu opens at the pointer and is kept inside the window. It closes on choosing an item, on a click outside, and on Esc. Up and Down move through the items.
- It opens three ways: right-click on an Explorer row, the three-dot button on a hovered Explorer row, and right-click on a row in an overview table.

### Menu contents

| Item | Actions, in order |
| --- | --- |
| Server | Open overview, New console, Refresh, then Edit connection…, Disconnect |
| Database | Open overview, New console (or Connect when not connected), then Copy name, Rename…, then Drop database… |
| Schema | Open overview, New console here, then Copy name, Rename…, then Drop schema… |
| Table, view, materialized view, foreign table | Open, Query in console, Show DDL, then Copy qualified name, Rename…, then Drop \<kind>… |
| Function, procedure, sequence, type | Open, then Copy qualified name, Rename…, then Drop \<kind>… |
| Column | Copy name, Rename…, then Drop column… |
| Role | Copy name, Rename…, then Drop role… Rename and Drop are disabled for the signed-in role |
| Extension | Copy name, then Drop extension… |
| Group (Tables, Databases and so on) | Refresh |

- Query in console opens a new console holding `select * from <name> limit 100;`.
- Rename shows F2 as its shortcut.
- Copy puts the name on the clipboard and confirms in the status bar.

### Rename dialog

- A dialog up to 500 px wide. Title “Rename \<kind>”, with “Current name: \<name>” under it in text-2.
- A “New name” input in mono, filled with the current name and selected, with focus.
- “Statement that will run”: a bordered surface box showing the statement, syntax-colored. It updates on every keystroke.
- Under the box, when it applies: “This name will be quoted, because it has capitals, spaces or special characters.” in text-3, or “Postgres names can be at most 63 characters.” in red.
- Buttons: outline Cancel and primary Rename. Rename is disabled while the name is empty, unchanged or too long.
- Enter runs it and Esc cancels.

### Drop dialog

- Title “Drop \<kind> \<name>?” with a red warning icon. Under it: “This permanently deletes the \<kind>. It cannot be undone.” A database adds “and everything in it”, and a column adds “and its data”.
- A checkbox, depending on the item (see the table below).
- A “Type \<name> to confirm” input for a database and for a schema that holds objects.
- “Statement that will run”, as in the Rename dialog. It changes as the checkbox changes.
- Buttons: outline Cancel and a danger button “Drop \<kind>”. The danger button stays disabled until the typed name matches and any required checkbox is ticked.

| Item | Checkbox | Typed confirmation |
| --- | --- | --- |
| Database with open connections | “Close its 2 open connections first”, required. Adds `with (force)` | Always |
| Database without connections | None | Always |
| Schema holding objects | “Also drop the 15 objects inside it”, required. Adds `cascade` | Yes |
| Empty schema | None | No |
| Table, view, routine, sequence, type, column, extension | “Also drop anything that depends on it”, optional. Adds `cascade` | No |
| Role | None | No |

### The database the window is using

Postgres refuses to drop or rename the database a session is connected to. For that database, both dialogs show an info banner and the app runs the statement through a second connection to another database, normally `postgres`.

- Drop: “This window is using \<name>. Olifant closes its tabs for this database and runs the statement through another one.” Afterwards the window continues on the other database.
- Rename: “This window is using \<name>. Postgres cannot rename a database from inside it, so Olifant runs this through another database and reconnects.”

### Statements

| Item | Rename | Drop |
| --- | --- | --- |
| Database | `alter database a rename to b;` | `drop database a;` or `drop database a with (force);` |
| Schema | `alter schema a rename to b;` | `drop schema a;` or `drop schema a cascade;` |
| Table | `alter table s.a rename to b;` | `drop table s.a;` |
| View | `alter view s.a rename to b;` | `drop view s.a;` |
| Materialized view | `alter materialized view s.a rename to b;` | `drop materialized view s.a;` |
| Foreign table | `alter foreign table s.a rename to b;` | `drop foreign table s.a;` |
| Function | `alter function s.a(args) rename to b;` | `drop function s.a(args);` |
| Procedure | `alter procedure s.a(args) rename to b;` | `drop procedure s.a(args);` |
| Sequence | `alter sequence s.a rename to b;` | `drop sequence s.a;` |
| Type | `alter type s.a rename to b;` | `drop type s.a;` |
| Domain | `alter domain s.a rename to b;` | `drop domain s.a;` |
| Column | `alter table s.t rename column a to b;` | `alter table s.t drop column a;` |
| Role | `alter role a rename to b;` | `drop role a;` |
| Extension | Not available | `drop extension a;` |

The optional checkbox appends `cascade` to a drop. Identifiers are quoted with double quotes whenever they are not plain lowercase names.

### After the statement runs

- On success the dialog closes and the Explorer, tab labels, overview pages and group counts update at once.
- Tabs that belong to a dropped item close. Dropping a schema closes its objects’ tabs, and dropping a database closes everything opened from it.
- The statement is added to History, and the status bar confirms it, for example “Renamed table to clients” or “Dropped database second”.
- On failure the dialog stays open and shows the server’s error in red under the statement.

## Keyboard shortcuts

Every shortcut the interface displays must work. On Windows and Linux, Ctrl replaces ⌘.

| Shortcut | Action | Where |
| --- | --- | --- |
| ⌘K | Open the search palette | Anywhere while connected |
| ⌘T | New console | Anywhere while connected |
| ⌘↵ | Run the statement | Console |
| ⌘E | Explain the statement | Console |
| ⌘O | Open the Connections dialog | Anywhere |
| ⌘⇧L | Switch between light and dark | Anywhere |
| ⌘⇧D | Disconnect | Anywhere while connected |
| F2 | Rename the selected Explorer item | Explorer |
| Enter | Connect to the first connection | Start page |
| ⌘N | New connection | Start page |
| ⌘F | Focus the connection filter | Start page |
| Enter, Esc | Keep or cancel a cell edit | Data grid |
| Enter | Apply the row filter | Data filter box |
| Enter, Esc | Run or cancel | Rename dialog |
| Up, Down, Enter, Esc | Move, choose, close | Menus and the search palette |
| Esc | Close | Any dialog |

## Known bugs and open points

Three bugs are visible in the current build, and nine points are not designed yet. The open points need a decision before they are built.

### Bugs in the current build

- The schema overview’s fact line reads “schema in schema hr”. It should read “In database \<name> · owner \<role>”.
- Extensions appear at server level in the Explorer. They belong under each database.
- Roles and Extensions show a count of 0. A server always has at least the signed-in role, so the lists are not being loaded.

### Not designed yet

| Point | What is missing |
| --- | --- |
| Connection failure | What a start page row and the Connections dialog show when connecting or Test fails |
| Read-only and Production | The checkboxes exist. What each one changes in the app is undecided |
| Open transaction | What happens when a console with an open transaction is closed or switched back to Auto-commit |
| Statement errors | How a failed statement appears in Result, Messages and History |
| Large results | Paging or loading more rows in the result and data grids |
| Explain on statements that change data | The plan is measured by running the statement, so inserts, updates and deletes need a safe way to do that |
| Creating objects | New database, schema and table actions |
| Review statement wording | Whether the review panel shows the exact statement sent to the server, including type casts, or the simplified form in this spec |
| Other plan findings | Only the stale-statistics finding is designed. Other findings need wording and a fix button |

## Acceptance checklist

The redesign is implemented when every item below is true in both themes. Each item can be checked by looking at the running app.

### Foundations and components

- [ ] Every color comes from the token tables, and no screen uses a black button or a toolkit default color
- [ ] Light and dark themes both work, switch from the title bar, and the choice survives a restart
- [ ] Inter is used for the interface and JetBrains Mono for SQL, identifiers and data
- [ ] Buttons exist in ghost, outline, primary, danger, icon-only and disabled forms at 28 px
- [ ] No view shows more than one primary button
- [ ] Object icons use their kind colors in the Explorer, tabs, search and overview tables
- [ ] Type labels and cell text use the data type colors, and NULL is italic text-3

### App shell

- [ ] The title bar has the icon, connection switcher, centered search button and theme button
- [ ] The window’s top edge and the status bar are tinted with the connection color
- [ ] The Explorer is 280 px wide with Refresh and New console buttons in its header
- [ ] Tabs show a kind icon, label, close button and an amber dot for unsaved work
- [ ] The active tab has a top line in its kind color and is scrolled into view when tabs overflow
- [ ] Closing the last tab shows the “Nothing open” state
- [ ] The status bar shows version, address, last action, a count and the transaction state

### Start page

- [ ] The app opens on the start page, and Disconnect returns to it
- [ ] Connections are listed in one card, most recently used first, with badge, name, address, version and last used
- [ ] Only the first row’s Connect button is primary
- [ ] Edit, Duplicate and Delete are icon buttons, and Delete asks for confirmation inside the row
- [ ] A row shows a “Connecting…” pill while connecting
- [ ] The filter box narrows the list as you type, and both empty messages exist
- [ ] The Google Cloud SQL card opens the Cloud SQL form
- [ ] “Jump back in” lists recent consoles, tables and plans, and opens them in one click

### Connections dialog

- [ ] New and saved connections are edited in the one dialog; there is no separate full-page form
- [ ] Inputs, dropdowns, buttons and checkbox labels take their colors from the tokens in both themes; nothing is white in the dark theme
- [ ] The identity row shows the emblem, the name and the 12 colors, and the emblem follows the chosen color
- [ ] The Direct form has the four sections Server, Sign-in, Encryption and Safety, and a pasted URL fills the fields
- [ ] The Cloud SQL form has the account type, project and instance from a list or typed in with a region, IAM or database user, and the network path
- [ ] Every dropdown is the custom dropdown, with a detail line per option
- [ ] Test connection shows the four steps, and a failure names the step with the server’s message
- [ ] Read-only and Production each have an explanation and are saved with the connection
- [ ] The dialog has one primary button, Connect, and no filled red Delete button

### Explorer tree

- [ ] The tree is server, then Databases and Roles, with schemas and Extensions under each database
- [ ] Every row has its kind icon, and groups show live counts
- [ ] Columns show their type, colored by family, and primary-key columns show a key
- [ ] The row for the active tab is highlighted across the full panel width
- [ ] Clicking a server, database or schema opens its overview, and clicking a column opens Structure
- [ ] Empty items show “empty”, and unconnected databases show “not connected”
- [ ] Hovering a row shows the three-dot button

### Console

- [ ] The toolbar has Run (primary), Explain, Format, the Auto-commit and Manual control, and the line count
- [ ] The editor has line numbers and syntax colors
- [ ] Format rewrites the statement with lowercase keywords and one clause per line
- [ ] Manual mode shows the “Transaction open” pill with Commit and Roll back
- [ ] Result, Messages and History switch the lower area
- [ ] The result grid spans the pane, shows types in headers, right-aligns numbers and dims timestamp fractions
- [ ] The empty result state shows the four shortcut hints
- [ ] History lists statements newest first and loads one into the editor on click

### Table tab

- [ ] One tab per object holds Data, Structure and DDL
- [ ] Objects without columns show DDL only
- [ ] The filter box supports plain text and `column operator value`
- [ ] Column headers sort in three steps and show an arrow
- [ ] Cells select on the first click and edit on the second, with Enter and Esc
- [ ] Edited cells, new rows and deleted rows each have their own mark
- [ ] The pending pill, Revert and Review and submit appear only with unsaved changes
- [ ] The review panel opens under the toolbar and shows formatted statements
- [ ] Submit runs in one transaction and saves nothing if any row changed underneath
- [ ] Tables without a primary key and views are read-only, with the banner
- [ ] Structure shows columns, indexes and checks as tables, never raw index SQL
- [ ] DDL has line numbers, Copy and Open in console

### Plan

- [ ] The header shows execution time, planning time and node count
- [ ] At most one finding is shown, in plain language, with a fix button
- [ ] The plan table has Node, Self time, Share of run, Rows and Estimated, with no Loops column
- [ ] Bars turn orange at 30% or more, and estimates that are far off are amber
- [ ] Selecting a node fills the details panel
- [ ] Tree and Text views both work

### Overview pages

- [ ] Server, database and schema each open an overview tab with a header, four tiles and tables
- [ ] The server page lists databases, roles and sessions
- [ ] The database page lists schemas, the largest tables and extensions
- [ ] An unconnected database shows the Connect banner
- [ ] The schema page lists every object and filters by kind
- [ ] An empty schema shows the empty card with Create a table
- [ ] Names in every table open the item, and sizes have bars

### Search palette

- [ ] ⌘K and the title bar button open it with the input focused
- [ ] It lists objects and commands, and typing filters both
- [ ] Arrow keys, Enter and Esc work

### Menus, Rename and Drop

- [ ] Right-click opens a menu on every Explorer row and every overview table row
- [ ] Each kind of item has the menu contents in the table
- [ ] Rename shows the statement live, warns about quoting, and disables the button for invalid names
- [ ] Drop database requires typing the name, and requires the checkbox when connections are open
- [ ] Drop of a non-empty schema requires typing the name and ticking the checkbox
- [ ] Rename and Drop are disabled for the signed-in role
- [ ] Dropping or renaming the database in use goes through a second connection
- [ ] After a rename or drop, the tree, tabs, overviews, counts, History and status bar all update

### Bugs

- [ ] The schema overview no longer reads “schema in schema”
- [ ] Extensions are under each database
- [ ] Roles and extensions load and show real counts
