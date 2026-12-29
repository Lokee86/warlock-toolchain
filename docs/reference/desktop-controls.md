# Warlock desktop controls and shortcuts

Parent index: [Reference](INDEX.md) · [Warlock manual](warlock-manual.md#optional-native-gui-warlock-ui) · [Illustrated guide to the numbers](gui-counts.md)

## Purpose

Use the desktop app to answer a question about a checkout, inspect the supporting code and decide what to test. The app reads the files on disk and a published graph of the repository. **Sync repository** brings the graph up to date after a source edit. **What if?** lets you explore a proposed change without writing it.

## Overview

| I want to… | Where to go |
| --- | --- |
| Open a checkout, update it or switch themes | [Window and workspace](#window-and-workspace) |
| Find a file, follow a function or narrow the map | [Arcana Map](#arcana-map) · [Search and filters](#search-and-filters) |
| See which projects use a service | [Architecture](#architecture) · [Territories](#territories) |
| Estimate who might need to change | [What if?](#what-if) · [Choose a checkbox](#which-change-should-i-check) |
| Trace a call between two symbols | [Constellation and the inspector](#constellation-and-the-inspector) |
| Browse definitions and read calls in context | [Symbols](#symbols) · [Source](#source) |
| Investigate an existing warning | [Pitlord](#pitlord) |
| Check documentation or read a design decision | [Archivist](#archivist) · [Decisions](#decisions) |
| Diagnose a missing tool, stale index or empty view | [Status and recovery](#status-and-recovery) |

**First trip through the app.** On an indexed checkout, open **Arcana Map**, type the name of a familiar function and select its definition. Choose **Model change**. Start with one change checked. Select a highlighted region, then choose a direct dependent in the right panel to open the call in **Source**. Return through **Arcana Map** and change the checkbox. Watch the direct count and the downstream paths. [Follow this sequence on Reliquary](../assets/INDEX.md).

## Window and workspace

[Build and launch the desktop app](warlock-manual.md#optional-native-gui-warlock-ui) with tools from the same revision. Run `warlock-ui --repo /path/to/checkout` to choose a repository. With no `--repo` it opens the current directory. Relaunch with a different path to switch checkouts. `--bundle /path/to/build` selects a specific tool bundle. You can set `WARLOCK_BUNDLE` for the same purpose. Use `-h` or `--help` to see the launch options and `-V` or `--version` to print the version. **Status** shows which checkout and snapshot you are reading.

Launch from a terminal with `warlock-ui --repo . --verbose` (or `-v`) to follow workspace loads and syncs on stderr. `-vv` adds tool lookup choices and counts of nodes, findings, documentation diagnostics and warnings. `--quiet` leaves routine terminal output off. Errors remain visible. `warlock-ui help` prints examples without opening a window.

| Control | What happens |
| --- | --- |
| Sidebar | Switch between eight screens. Hover over a name for its scope. Badges refer to the loaded workspace or the full check. Searching in one screen leaves these totals alone. A missing check badge can mean the check is running or unavailable. |
| **Theme** | Choose **Warlock**, **Moonlit Tide** or **Parchment**. Switching preserves your work in the current window. A new window starts in Warlock. |
| **Refresh** | Reread the published snapshot and rerun the checks. Use this after repairing a tool or publishing an index from another process. Source edits still need indexing. |
| **Initialize & sync** | On a new checkout with no Lexicon store, create the first local index and sync Arcana. Warlock leaves existing stores intact if they fail to load. |
| **Sync repository** | Scan the checkout with Lexicon, sync Arcana and load the results. Wait for **Working…** to finish. A failed sync leaves the previous view open with a failure message. |
| **Live auto-reload** in **Status** | Starts on. Every two seconds the app checks whether the published snapshot marker changed. Editing a file alone does not publish a snapshot. Turn this off to keep the current view while another process indexes. |

**Before reloading**, note any symbol names, paths and change options you need. Loading a workspace replaces the graph. It resets the camera, pins, map filters, selections, history, call path, scenario, source preview, map restriction on findings and symbol kind. The map mode, relationship lens, Pitlord overlay and theme persist. **Symbols**, **Pitlord** and **Archivist** have separate search text. Check the text and severity controls if a list still looks narrow.

## Arcana Map

A star is one indexed node. A node can be a function, file, parameter or another item. An edge is one relationship. Territories group nodes by path. **Architecture** summarizes cross-region links, **Constellation** shows individual nodes and **What if?** follows possible effects. The same code keeps its 3D position across the three views.

### Mouse and keyboard

| Action | Result |
| --- | --- |
| Hover over a region, label or star | Read counts for that item. Region cards describe the current view. In Constellation, edge totals cover all relationship kinds and the finding count covers the file. |
| Click a region or star | Select the item for the current view. Selecting an item can replace a search pin and restore the side panel. Click empty space to clear a map selection. |
| Left-drag or use the arrow keys | Orbit the map. Try a [quarter turn](../assets/warlock-side.jpg) to separate overlapping stars. |
| Right-drag or middle-drag | Pan the camera. |
| Scroll over the map or press **+** / **−** | Zoom. The bottom buttons also work. The keyboard accepts `=` for in and `_` for out. Scroll over a panel to read more of its list. |
| **Orbit** | Start or stop automatic rotation. |
| **Fit** | Reset framing and orientation. In a multi-region change, leave the detail view. Active filters and the change target remain. |
| **Expand** / **Restore** | Hide or bring back the sidebar, header and details for more map space. Search and map controls stay available. |

Map shortcuts work when the map has the keystroke. Text inputs and search results handle their own keys. Narrow windows move search to a second row. Scroll the right panel for controls below the fold.

### Search and filters

1. Click **Find function or file** or press **Ctrl+F** (**Command+F** on macOS). Type part of a name, filename or path. Search ignores case and accepts either slash direction. Exact matches rank first. A matching file has one file result and can have separate callable results in source order.
2. Read the kind, path and line to distinguish names. Use **Up** and **Down**, **Prev** and **Next** in groups of five, then **Enter** or a click to select. **Esc** dismisses the results. The range above the list tells you which results you are viewing.
3. Selecting a result centers a ringed pin without hiding surrounding code. Click its name to recenter, **Clear** to remove it or **Source** to read a local file. A file without a file node uses an indexed symbol as its anchor. Directory and synthetic entries can lack a source action.
4. A callable result offers **Model change**. During a change the target keeps its gold marker. A second search pin uses the theme’s accent and can show a reason, **Outside estimate** or **Outside filters**. Locating a caller leaves the original scenario in place.

Open **Filters** in any view. Choose a group, exact kind, language and region. A node must satisfy **all** active conditions. Choosing a region also moves the camera there. **Reset** removes every condition. Closing the row keeps the filters in effect and shows how many conditions are active. **Reset filters** on an empty map is another way back.

| Group | Nodes included |
| --- | --- |
| **All nodes** | Any node matching the remaining conditions. |
| **Functions & methods** | Functions, methods, constructors and procedures in project code. |
| **Types & interfaces** | Types, structs, classes, interfaces, traits, protocols, enums, unions and type aliases. |
| **Files & modules** | Files, modules and packages. |
| **Has callers** | At least one incoming resolved, observed or possible call. A publish event alone does not qualify. |
| **Isolated** | No incoming or outgoing edges in the loaded graph. Hiding a neighbor does not make a node isolated. |
| **Interstack contracts** | Shared contract nodes such as configuration keys. Pair this with **Interstack** to inspect contracts. To see the connecting code too, switch back to **All nodes**. |
| **Nodes in flagged files** | Every node in a file with any Pitlord finding. Available after a successful scan. Several nodes can share one finding. |

**Nodes in graph** counts matches across the loaded graph. Rendering a crowded area draws a subset. Selecting a search result can reveal an item outside the filters. By contrast, following **Focus on map** from another screen resets filters that would hide the destination.

## Architecture

Start with the [overview](../assets/warlock-architecture.jpg). A region usually represents a top-level directory. Projects under `crates`, `packages`, `services` and `apps` get separate regions. The map can split a single root directory one level deeper. Counts in **Regions** are nodes. Architecture omits some non-code territories. [See why 41 territories can produce 38 regions](gui-counts.md#why-are-there-41-territories-but-38-regions).

| Lens | Relationships between regions |
| --- | --- |
| **Dependencies** | Resolved and observed calls, imports, dependencies, implementations, inheritance and references. |
| **Calls** | Resolved and observed calls. An arrow from A to B means A calls B. |
| **Interstack** | Relationships touching a shared contract, including code in the same language. |

Each ordered pair of regions contributes one link. Its weight counts the individual crossing edges. The overview draws the strongest outgoing route for each region when space allows. Click a region, its label or its row in the panel.

- **Depends on** lists outgoing links. **Used by** lists incoming links. The panel ranks up to 80 in each direction by edge count. An entry such as `calls × 12` counts twelve indexed call edges. Select the other region to continue along that link.
- **View source** opens an example when a source path is available. **Zoom in** frames the region. **All regions** clears the selection.
- **What if? · Choose function** starts the picker in a region containing callable code. **Open … Pitlord findings** takes the current set of file findings to [Pitlord](#pitlord).

### Pitlord diamonds

Use the overlay menu in any map view. **Pitlord findings** marks existing findings. A red diamond means at least one is high severity. **Blast radius** limits the overlay to the `impact-blast-radius` file rule. **Pitlord off** hides the markers. These choices leave the underlying graph and the hypothetical change unchanged.

[![A region hover card separates 28,537 nodes from 152 existing Pitlord findings.](../assets/warlock-hover.jpg)](../assets/warlock-hover.jpg)

A diamond counts findings in the files represented by a region or group. A file can contain several symbols, so a diamond beside a star can refer to another function in that file. Open the findings and check their locations. If the overlay says **Pitlord unavailable**, [check the scan](#status-and-recovery).

## What if?

Start with **Model change** on a callable search pin, **What if?** in the inspector or **Choose a function** in this view. A selected architecture region narrows the picker. **Search all regions** removes that restriction. The picker lists up to 80 matching functions by incoming edge count. Use the map search for other definitions.

Selecting a function makes it the target and starts with **Change number of parameters**. **Change target** reopens the picker. The inspector also accepts other symbol kinds. Those offer **Change behavior** and **Remove symbol**, with behavior selected initially.

### Which change should I check?

Hover anywhere on a checkbox row for its rule. The letter and number summarize **direct dependents for that option alone**, across the loaded graph. **A · 107** means 107 distinct dependents. The same letter means exactly the same set. Two different letters can overlap or have equal counts. Checking several boxes takes the union. Clearing the last one leaves only the target.

[![The parameter count checkbox explains which calls qualify while the full estimate stays visible.](../assets/warlock-checkbox.jpg)](../assets/warlock-checkbox.jpg)

| Checkbox | What qualifies for direct review |
| --- | --- |
| **Change number of parameters** | Calls that may need a different argument list, plus signature references. |
| **Rename a parameter** | Calls naming that parameter and calls forwarding keywords. For Rust, Go, Java, JavaScript, TypeScript, C and C++, Warlock treats calls as positional. A rename alone can leave zero callers. Check local uses in the definition. |
| **Change a parameter type** | Calls passing a matching named argument, any positional argument or unpacked arguments, plus signature references. Verify the argument position and type in source. |
| **Rename the function** | Calls, imports, dependency edges, references and uses that pass the function elsewhere. |
| **Change return values** | A caller uses the result, for example in a comparison, assignment or return. A known discarded result alone does not qualify. |
| **Change number of return values** | A caller unpacks, indexes into or forwards the result, or has a signature reference. Compare `x, y = fetch()` with `data[fetch()]`. Only the first example unpacks the result. |
| **Change the return type** | A caller consumes the result, or a reference depends on the signature. Check compatibility at the use site. |
| **Change behavior** | Calls and reads that could observe a behavioral change, even when the caller ignores the return value. |
| **Remove the function** | Callers, readers, importers, dependencies, references and places that pass the function elsewhere. |

Signature references include references, implementations and overrides. When the index provides parameter names, **Rename a parameter** and **Change a parameter type** share one selector. It starts on the first name alphabetically. Choose the intended parameter. Without a name, the check considers any named argument. The positional type check is deliberately broad.

### Read the affected set

- **Direct** counts symbols one step from the target. **Downstream** counts callers two to four steps away. Warlock counts each symbol once at its nearest step and excludes the target. Follow the arrows from the changed code toward its callers. [Compare arrow direction with Architecture](gui-counts.md#which-way-do-the-arrows-point).
- **All affected** gives the complete estimate for this loaded graph. **After filters** shows matching dependents and their original distances. A hidden intermediate can leave a gap in the arrows. The target stays visible. The banner shows the matching fraction, or **No dependents · target only** for an empty estimate.
- With several regions, gold marks the target region, pink marks other regions containing direct dependents and green marks downstream-only regions. The panel key and hover text give the same information without relying on color. A region can contain both kinds. A diamond includes existing findings in the represented files, including the target file.
- Select a region to scope the list, then **Zoom in** to see callers. A single affected region opens at this scale. At each hop, more than six dependents can be grouped by file. Select a star or group to narrow the list. **All effects** clears that selection. **All regions** or **Fit** returns to the regional overview.
- Read each result’s reason. Click it to open the matching call line when available, otherwise the definition. **Show more** adds 50 rows. A selected region can also list the target for context. Its row says **Change target**. The button above the graph with that name starts a new selection.

[![The graph filter matches 5,142 nodes. Of the 352 affected symbols, 13 match the method filter.](../assets/warlock-method-filter.svg)](gui-counts.md#why-do-i-see-13-of-352)

**How much confidence should I have?** Wait for **Checking call sites…** to finish. Warlock inspects current source in up to 64 direct caller files using Rust, Python, Go, JavaScript, TypeScript and C# grammars. It can follow parentheses, `await` and Rust’s `?`. Missing evidence, indirect calls and possible edges can keep a caller in the list for **review**. Uncertainty can propagate to downstream callers. Unindexed code, aliases and runtime dispatch may hide other callers. Verify the source and run focused tests. The model checks usage patterns and cannot establish type compatibility or predict runtime results.

## Constellation and the inspector

[Constellation](../assets/warlock-constellation.jpg) shows individual nodes. **Map overview** counts loaded nodes and matches. The edge and territory totals cover the full loaded map. Click a territory row to center it. At a distance the renderer prioritizes linked nodes and cross-region endpoints. Zoom to separate nearby stars. A line can represent a definition or read as well as a call.

Open **Display**. Toggle **Glow** for star halos, **Regions** for territory outlines, **Edges** for connections and **Labels** for names. With a symbol selected, **Isolate** emphasizes its neighborhood, impact and traced path. **Done** closes the controls. Use **Hide panel** to make room or **Inspector** to bring back details.

1. Select a star. Read the kind, name, path, language and line. **Source** opens the definition. **What if?** models a change. **Back** clears the symbol selection. Use the two bottom history arrows to revisit previous and later selections.
2. **Arcana impact** requests dependents up to four hops away, independently of What if? and map filters. It previews the first 24. Select a result to locate it or choose **Outside map · open source** when the file is available locally. An error here means the query failed. With no impact rows, **Neighbors** lists up to 14 distinct adjacent nodes across relationship kinds.
3. To trace a route, select the **caller**, click **Set Path Start**, then select the destination. **Pinned as Start** marks the origin. **Call path** shows the shortest directed chain on the loaded graph. One hop is one edge. For a missing path, check direction and map coverage. **Clear Path** removes the starting point and trace.
4. The inspector also previews up to 12 Pitlord findings in the symbol’s file. Search its path in [Pitlord](#pitlord) for the full list.

Call paths and the Source call lists can follow possible calls and integration edges such as an endpoint handler, process invocation or message exchange. The **Calls** lens in Architecture uses resolved and observed calls.

## Territories

Read each card’s path group, language, node count, internal edges, cross-territory edges and Pitlord findings. The cards cover all loaded territories, independently of map filters. A crossing edge appears on both endpoint cards. Adding those numbers counts each crossing twice. Hover over the breakdown for this rule. **Focus on map** opens the territory in Constellation.

**0 Pitlord findings** means a successful scan had none for this territory. **Pitlord unavailable** means the scan failed. **Check Status** opens the warning. [See how to recover](#status-and-recovery).

## Symbols

Type a name or path and optionally change **All kinds** to a specific kind. This searches the loaded nodes independently of map filters. Read the matching count above the list. **Show more symbols** adds 200 matches. Changing the search or kind returns to the first page. Clear the text and choose **All kinds** to start over.

Select a row to focus its star in Constellation, or use **Source** for the file. Hover over the edge count for incoming and outgoing totals. A symbol can have several edges to the same neighbor. The number covers all relationship kinds.

## Source

Open **Source** from a symbol, pin, dependency, change result or finding. The sidebar returns to the last preview. The file must be UTF-8 text inside this checkout, at most 4 MiB. The reader shows up to 400 lines around the requested location. The header shows the displayed range and full line count. Scroll the code and side panel independently.

| Control or list | Scope and action |
| --- | --- |
| **Focus on map** | Open the associated node in Constellation. Disabled when the preview has no map anchor. |
| **File symbols on map** | Up to 60 mapped items in this file. Click one to jump to its definition in the reader. |
| **Callers from other files** | Up to 25 distinct outside symbols calling into the file. Click one to inspect it on the map. |
| **Called in other files** | Up to 25 distinct outside symbols called from this file. Click one to inspect the destination on the map. |
| **Pitlord findings in file** | Up to 20 findings for the entire file. Use the path in Pitlord to see more. |

The side panel covers the whole file, including code outside the displayed lines. The preview reads current disk contents. If a line no longer matches its symbol, sync after the edit. Use your editor for changes or a larger file.

## Pitlord

**Full scan** gives high, warning and info totals for the scan, including results outside any map selection. Choose **All**, **High/Error**, **Warning** or **Info**. Search by rule ID, path or text in the summary. The line above the cards gives the number matching both conditions and the size of the set searched.

- Opening findings from the map starts with that selection, all severities and an empty search. **Clear selection** removes only the map restriction. Clear the text and choose **All** to see the complete scan. Visiting another tab alone preserves the restriction.
- Read the severity, rule, summary and location. Hover over a complexity, blast radius, dependency pressure or hub bottleneck summary to see how the rule measures the code. The same hints appear in Source and the inspector. In `writer.rs:444`, 444 is a source line. A complexity of 16 against a threshold of 15 describes branching in a function. A blast radius of 92 direct production-file dependents describes other files using that file. [Read the worked example](gui-counts.md#what-does-a-pitlord-warning-measure).
- **View on map** locates a node for that path. **Outside map** means the file has no loaded node. **Source** opens the reported location when readable. Use [What if?](#what-if) to narrow the investigation to a specific edit.

## Archivist

Review the full documentation check, then search its diagnostics by code, path or message. A result shows a severity, code, location and message. The list previews up to 200 matches. Narrow the search to find an omitted result. Clear the query to review the first page again. Read or edit the indicated Markdown file in your editor, then choose **Refresh** to rerun the check. **Results unavailable** links to workspace status.

## Decisions

Select a record in the left list and scroll its Markdown text on the right. Warlock reads regular `.md` files directly under `docs/decisions/` in filename order. If it loads none, it tries `docs/adr/`. It loads up to 32 KiB per record and selects the first on reload. For a missing decision, check the directory and filename extension, then refresh.

## Status and recovery

**Status** shows the repository path, snapshot, warnings, **Graph nodes by language**, **Loaded graph and checks**, **Live auto-reload** and **Toolchain versions**. A language bar compares its node count with the largest count. The sidebar Status badge counts workspace warnings. The header can shorten a long message. Inspect the full workspace warnings here.

| Symptom | What to do |
| --- | --- |
| **No snapshot yet** | Use **Initialize & sync** if offered. With an existing Lexicon store, use **Sync repository**. |
| **Empty map** or **Map unavailable** | Open **Workspace status**. Verify the checkout, tool paths and adapters. An empty snapshot can have no indexed code. For a working graph with no visible results, reset filters and turn off **Isolate**. |
| **Partial** | The map can request 100,000 nodes and pin up to 100,000 additional IDs in the same export. Omitted nodes can break apparent paths. Check a missing relationship with [Arcana](arcana.md) before concluding there is none. |
| **Pitlord unavailable**, **Results unavailable** or missing findings | Read the warning. For a stale index, choose **Sync repository**. For a missing binary or version mismatch, use a matching bundle and reopen or refresh. Confirm the scan completed before interpreting a zero. |
| Unexpected results after editing | Compare the repository and snapshot with the intended checkout. If using `ARCANA_STATE_DIR`, check that the selected store is current. Sync, then repeat the search or scenario. |
| **Sync failed** | The previous data can still be visible. Check access to the checkout, local state, configured adapters and versions. Use the [diagnostic reference](diagnostics.md) for command-line diagnostics before retrying. |

## Related docs

[Launch and setup](warlock-manual.md#optional-native-gui-warlock-ui) · [Illustrated counting guide](gui-counts.md) · [Screenshots and video](../assets/INDEX.md) · [Installation](installation.md)

## Notes

The examples describe one [Reliquary snapshot](../assets/INDEX.md#follow-a-change-through-reliquary). Counts change with your repository, enabled adapters, scan results and filters. The desktop app is an optional build. A released bundle can have a different set of tools from the source checkout.
