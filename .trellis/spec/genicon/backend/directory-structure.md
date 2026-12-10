# Directory Structure

## Overview

`genicon` renders the brand SVGs into the icon assets the app and installer use. The outputs are committed; the tool is rerun only when the SVGs change.

## Layout

```text
tools/genicon/src/main.rs
```

## Module Organization

- Inputs: `crates/app/assets/brand/arke.svg` (large, detailed) and `arke-small.svg` (40 px and below, solid, grid-aligned).
- Outputs: `crates/app/assets/brand/arke.ico`, `arke-32.png`, `arke-96.png`, `installer/wizard-*.bmp`.

## Rules

- `resvg` runs without text or system fonts; the SVGs contain all geometry.
- Rendering parameters (sizes, scaling, transparency) stay in `main.rs` next to the output paths they affect.
- Outputs are committed; a change to the SVG or render code must include the regenerated binary assets.
- CLI tool: prints progress and stops on errors; the crate-level `#![allow(..., reason = "...")]` documents that.

## Reference Files

- `tools/genicon/src/main.rs` — the mapping from SVG to each committed output.
