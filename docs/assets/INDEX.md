# Warlock in action

[Watch the 28-second demo (MP4, 4.6 MB)](warlock-map.mp4) · [Run the desktop app](../reference/warlock-manual.md#optional-native-gui-warlock-ui) · [Back to the README](../../README.md)

If GitHub shows a file page, choose **Download raw file** to play the video locally.

## Follow a change through Reliquary

The silent video uses the native Warlock renderer with the graph of [Reliquary at `33994fc`](https://github.com/Lokee86/Reliquary/tree/33994fc21bf707cf3c8bb90663a1c8273f0d82ad). The captions and chapters follow the steps below. The counts describe this snapshot and may change with the code or index.

| Time | What happens on the map |
| --- | --- |
| 0:00 | [Architecture](warlock-architecture.jpg) groups 124,189 nodes into 38 regions. Arrows show dependencies. Diamonds mark Pitlord findings. |
| 0:03 | Type `create_path`. Two methods match. Choose the one in `rel_writer.rs` at line 86. |
| 0:06 | The map zooms to the gold marker. Choose **Model change**. |
| 0:09 | [Change number of parameters](warlock-parameters.jpg) highlights 107 direct and 245 downstream dependents across seven regions. |
| 0:13 | Open **Filters** and choose the `method` kind. The map shows 13 matching dependents. The side panel keeps the full estimate. |
| 0:16 | Reset filters and leave only [Change number of return values](warlock-returns.jpg) checked. The map now shows one direct and 149 downstream dependents across six regions. |
| 0:20 | Search for [`create_current_path`](warlock-caller.jpg). The violet marker identifies a caller that [forwards the result](https://github.com/Lokee86/Reliquary/blob/33994fc21bf707cf3c8bb90663a1c8273f0d82ad/crates/reliquary-owner-session/src/session/rel_writer.rs#L74-L83). |
| 0:25 | Choose **Expand** and **Fit** to see the caller and the gold change target in context. |

## Explore individual symbols

In **Constellation**, choose **Functions & methods** and **python**, then search for `wire_field`. The gold ring locates the definition among 280 matching symbols. The same search and filters work in **Architecture** and **What if?**.

[![The Constellation view shows wire_field in the tools region with Python functions and methods visible.](warlock-constellation.jpg)](warlock-constellation.jpg)

## Terminal walkthrough

The [terminal demo](warlock-demo.gif) follows `lexicon init`, `arcana sync`, `lexicon calls`, `pitlord scan` and `scribe check`. Follow the [quick start](../../README.md#60-second-quick-start) to index your own repository.
