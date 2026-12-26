# What do the numbers in Warlock mean?

Parent index: [Reference](INDEX.md) · [Desktop manual](warlock-manual.md#optional-native-gui-warlock-ui)

## Purpose

Use this guide to read the map, decide which callers to check and tell an existing warning from a possible effect of a change. The examples use [the demo](../assets/INDEX.md) and [its Reliquary snapshot](https://github.com/Lokee86/Reliquary/tree/33994fc21bf707cf3c8bb90663a1c8273f0d82ad). Your counts will vary.

## Overview

| If you want to know… | Start here |
| --- | --- |
| How many symbols could this change affect? | [**Change effects** gives the full estimate.](#which-callers-should-i-check) |
| How many match my filters? | [Read **affected shown** above the map.](#why-do-i-see-13-of-352) |
| What does the diamond count? | [It counts existing Pitlord findings in the files represented here.](#what-does-the-diamond-count) |
| Why are there fewer arrows than links? | [Architecture groups relationships and draws a selection.](#which-way-do-the-arrows-point) |
| Why did the number stay the same after I searched? | [The sidebar keeps totals for the loaded data.](#which-numbers-stay-put) |
| Can I trust a zero? | [Check **Status** and the active filters.](#when-can-i-trust-a-zero) |

## What does the diamond count?

On the [parameter change map](../assets/warlock-parameters.jpg), look just above the gold star. Read `owner-session · 133 ♦ 7` in two parts.

![The 133 counts 66 direct plus 67 downstream dependents in owner-session. The diamond marks seven existing Pitlord findings in three files.](../assets/warlock-region-label.svg)

Select **owner-session** to see the split in the side panel. Choose **Open 7 Pitlord findings** to see the findings and their locations. A finding can concern a different function in the same file. The change preview runs without editing code or creating new findings.

Switch to [**Architecture**](../assets/warlock-architecture.jpg) with filters reset. The same region now shows **♦ 152** because the map includes the whole region. Hover over it to see **28,537**, the number of nodes in that region. In **What if?**, the hover count follows the affected symbols instead.

With **Pitlord findings**, a red diamond means at least one finding has high severity. With **Blast radius**, the count includes only Pitlord’s file-level blast radius findings. [See how to read a file warning](#what-does-a-pitlord-warning-measure).

## Which callers should I check?

[Find `rel_writer.rs`](../assets/warlock-search.jpg), choose **Next**, select [`create_path` at line 86](https://github.com/Lokee86/Reliquary/blob/33994fc21bf707cf3c8bb90663a1c8273f0d82ad/crates/reliquary-owner-session/src/session/rel_writer.rs#L86) and choose **Model change**. Reset filters. Start with **Change number of parameters** alone.

- **Direct** means one step from the target. Check these symbols first. Depending on the proposed change, a call, import or reference can qualify.
- **Downstream** means two to four steps away along caller chains. These are candidates for follow-up tests.
- **Affected** counts each dependent once, even if several routes lead to it. The gold target stays on the map and contributes no dependent to the total.

| Checked options | Direct | Downstream | Affected |
| --- | ---: | ---: | ---: |
| [Change number of parameters](../assets/warlock-parameters.jpg) | 107 | 245 | 352 |
| [Change number of return values](../assets/warlock-returns.jpg) | 1 | 149 | 150 |
| Both together | 107 | 245 | 352 |

**Why does checking both leave the total unchanged?** The one direct caller that forwards the result, [`create_current_path`](../assets/warlock-caller.jpg), already belongs to the first set. Its downstream callers are included too.

Read **A · 107** beside a checkbox as “this option alone would select 107 direct dependents.” Options with the same letter select exactly the same symbols. Different letters can still overlap, even when the counts match. Use the combined summary below the checkboxes.

When many callers are the same number of steps away, Warlock can group them by file. A label ending in `×6` represents six symbols from the same file at that step.

## Why do I see 13 of 352?

With only **Change number of parameters** checked, open **Filters** and set **All kinds** to `method`. [See the filtered screen](../assets/warlock-methods.jpg).

![The filter matches 5,142 methods in the graph. Of the 352 symbols in the full estimate, 13 are methods, three direct and ten downstream.](../assets/warlock-method-filter.svg)

- **Filters** counts every matching node in the loaded graph. Here, `5142 nodes` means all methods.
- **Change effects** keeps the full estimate of 107 direct plus 245 downstream dependents.
- **13 of 352 affected shown** counts the methods in that estimate. A hidden caller can leave a gap in a route. **Reset** restores the other affected symbols.

Choosing a search result moves the camera to the match. It leaves the filter and change target in place. The gold target and a search pin can remain visible even when they fall outside the filter.

## Which way do the arrows point?

Imagine an app that calls a writer, which calls storage. Each belongs to a different region. Choose **Calls** in **Architecture** to follow calls toward storage. In **What if?**, start at the changed storage function and follow possible effects back to its callers.

![Architecture points from app to writer to storage. A storage change points back to the writer as a direct dependent and the app as a downstream dependent.](../assets/warlock-arrow-direction.svg)

### Why are there 41 territories but 38 regions?

In the [opening view](../assets/warlock-architecture.jpg), **Symbols** counts all 124,189 loaded graph nodes. A node can represent a method, parameter, file, directory or other indexed item. **Territories** groups them by path. The **Dependencies** view shows 38 code regions and leaves out three groups for repository metadata, dependencies and configuration keys. The **Interstack** view can include shared contracts.

### What is the difference between a link and an edge?

If two methods in one region call a method in another, those two call relationships make **one** directed link between the regions. A call in the opposite direction adds a second link.

| Where you look | What it counts |
| --- | --- |
| **Architecture** · 176 links | Distinct pairs of regions, with direction, for the active lens and filters. The default overview draws the strongest outgoing link per region. Select a region to see more. |
| **owner-session** · 5,315 relationships | Individual relationships entering or leaving that region under **Dependencies**. |
| **Territories** · 5,614 cross-territory | All types of edges crossing that territory’s boundary. Both ends count the edge on their own cards. Internal edges stay inside one territory. |
| **Constellation** · 282,500 map edges | Edges across the loaded graph, including relationships such as definitions and reads. Zoom changes how many stars and lines the app draws. |

## What does a Pitlord warning measure?

In **Architecture**, reset filters, choose **Pitlord findings**, select **owner-session** and open its findings. Choose **Warning** and search for `rel_writer.rs`. [See the three matching warnings](../assets/warlock-warnings.jpg).

| What you see | What it covers |
| --- | --- |
| **554** in the sidebar | The full scan. The severity totals above the list cover the same scan. |
| **152 mapped findings** | The selection from the map, before the severity and text filters. |
| **3** result cards | Two complexity warnings for other functions and one warning about the file. |

In the first warning, **16** is the function’s cyclomatic complexity, a measure of branching in its control flow. It exceeds the warning threshold of **15**. Open **Source** to inspect the function at `rel_writer.rs:444` (line 444).

In the file warning, **92 direct production-file dependents** means 92 other production files depend on this file. That is about **12% of 786** peer files. **24** is the detector’s trigger for this measure. Use **What if?** for an estimate about a specific function.

**Clear selection** removes the map restriction. Clear the text and choose **All** to see the full scan. On the map, **Files with findings** keeps every node whose file has a finding. Its count is in nodes, even if many share one file.

## Which numbers stay put?

The **Symbols** sidebar total stays at 124,189 when you search for `create_path` and get two methods. The sidebar counts the loaded graph. Your search narrows the list.

| Screen or label | How to read it |
| --- | --- |
| **Symbols** · `122 links` on `RelWriter::create_path` | Incoming and outgoing edges of all kinds, including non-call relationships. One neighbor can have multiple edges. The **Related neighbors** heading counts the preview, up to 14 neighbors. |
| **Arcana impact** · `d1`, `d2` | Dependents up to four hops from the selected symbol, independent of the change checkboxes. `d1` means one hop away and `d2` means two. The inspector lists the first 24. **Traced path** counts hops between successive nodes. |
| **Source** · `lines 1-400` | The displayed range within the file. Incoming callers and outgoing calls cover the file, with up to 25 distinct symbols outside it in each direction. The inspector’s Pitlord count also covers the file. |
| **Archivist** and **Decisions** | Documentation diagnostics and loaded decision records, respectively. The Archivist list shows up to 200 matches. |
| **Status** | The sidebar badge counts workspace warnings. **Languages in graph** counts nodes per language. **Loaded graph** reports nodes, edges, Pitlord findings and Archivist diagnostics. |

## When can I trust a zero?

1. **Check Status.** If it says **Findings Unavailable**, the current **Territories** cards can still say `pitlord 0`. Treat that as unknown. For a stale snapshot, choose **Sync repository**. For a tool error, resolve the warning and choose **Refresh**.
2. **Reset filters.** Zero matching rows can mean the search excluded every result. **Partial** means some nodes were omitted from the map. Links to those nodes can be missing.
3. **Check the scenario.** With **Rename a parameter** alone, this Rust method shows `0 affected · 1 region`. Its callers pass arguments by position. The one region contains the target. Unindexed or dynamic calls can escape detection, so verify the change in source and run focused tests.

## Related docs

[Map controls and search](warlock-manual.md#explore-the-map) · [What each change checks](warlock-manual.md#model-a-function-change) · [Demo and screenshots](../assets/INDEX.md)

## Notes

The examples use a fully loaded graph. The diagrams show how the counts relate. The screenshots show the labels as they appear in the app.
