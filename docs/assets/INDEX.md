# Warlock in action

[Watch the 28-second demo (MP4)](warlock-map.mp4) · [Run the desktop app](../reference/warlock-manual.md#optional-native-gui-warlock-ui) · [Back to the README](../../README.md)

If GitHub shows a file page, choose **Download raw file** to play the video locally.

## Follow a change through Reliquary

The silent video uses the native Warlock renderer with the graph of [Reliquary at `33994fc`](https://github.com/Lokee86/Reliquary/tree/33994fc21bf707cf3c8bb90663a1c8273f0d82ad). The captions and chapters follow the steps below. The counts describe this snapshot and may change with the code or index.

| Time | What happens on the map |
| --- | --- |
| 0:00 | The [Architecture map](warlock-architecture.jpg) rotates a quarter turn. The graph has 124,189 nodes. This view shows [38 code regions](../reference/gui-counts.md#why-are-there-41-territories-but-38-regions). Arrows show dependencies. Diamonds mark Pitlord findings. |
| 0:03 | Type `rel_writer.rs`. The file appears first, followed by its methods. Choose **Next** and [select `create_path` at line 86](warlock-search.jpg). |
| 0:06 | The map zooms to the gold marker. Choose **Model change**. |
| 0:09 | [Change number of parameters](warlock-parameters.jpg) highlights 107 direct and 245 downstream dependents across seven regions. |
| 0:13 | Open **Filters** and choose the `method` kind. The map shows [13 matching dependents](warlock-methods.jpg). [Why do the two totals differ?](../reference/gui-counts.md#why-do-i-see-13-of-352) |
| 0:16 | Reset filters and leave only [Change number of return values](warlock-returns.jpg) checked. The map now shows one direct and 149 downstream dependents across six regions. |
| 0:20 | Search for [`create_current_path`](warlock-caller.jpg). The violet marker identifies a caller that [forwards the result](https://github.com/Lokee86/Reliquary/blob/33994fc21bf707cf3c8bb90663a1c8273f0d82ad/crates/reliquary-owner-session/src/session/rel_writer.rs#L74-L83). |
| 0:25 | Choose **Expand** and **Fit** to see the caller and the gold change target in context. |

[Desktop controls and shortcuts](../reference/desktop-controls.md) · [Read the region labels](../reference/gui-counts.md#what-does-the-diamond-count) · [Follow the arrows](../reference/gui-counts.md#which-way-do-the-arrows-point) · [Read a Pitlord warning](../reference/gui-counts.md#what-does-a-pitlord-warning-measure)

## Read the map from two angles

| Fit | A quarter turn to the right |
| --- | --- |
| [![Architecture with the gold orientation ring crossing above the central cluster.](warlock-architecture.jpg)](warlock-architecture.jpg) | [![The same 38 regions from the side, with the tools region in front.](warlock-side.jpg)](warlock-side.jpg) |

Follow the pink **tools** region as you orbit. Its stars come forward and grow brighter. Click **Fit** to return to the starting angle. Switch to **What if?** to follow the same regions through a change.

## Explore individual symbols

In **Constellation**, choose **Functions & methods** and **python**, then search for `wire_field`. The gold ring locates the definition among 280 matching symbols. The same search and filters work in **Architecture** and **What if?**.

[![The Constellation view shows wire_field in the tools region with Python functions and methods visible.](warlock-constellation.jpg)](warlock-constellation.jpg)

## Switch themes

Choose **Theme** at the bottom of the sidebar. Both screenshots show the same Reliquary snapshot at the starting camera angle. On Parchment, follow the dark arrows across the lighter outlines at each crossing. The number beside a diamond counts Pitlord findings in the region.

| Moonlit Tide | Parchment |
| --- | --- |
| [![Silver labels on the teal Moonlit Tide map.](warlock-tide.jpg)](warlock-tide.jpg) | [![The light Parchment map with dark labels and a bronze orientation ring.](warlock-parchment.jpg)](warlock-parchment.jpg) |

## Terminal walkthrough

The [terminal demo](warlock-demo.gif) follows `lexicon init`, `arcana sync`, `lexicon calls`, `pitlord scan` and `scribe check`. Follow the [quick start](../../README.md#60-second-quick-start) to index your own repository.
