<h1 align="center">OpenSpriteLab</h1>

<p align="center">
  <b>Open-source, Rust-native lab for hand-drawn 2D game sprites. Parametric like CAD, inked like a sketchbook, and drivable by an AI agent over MCP.</b>
</p>

<p align="center"><img src="docs/gallery.png" alt="Sprites made with OpenSpriteLab recipes: a rope-wrapped bone, a glowing red claw slash, a beveled card frame on a blue nebula tile, a teal rune stone, a sagging chain, a smoke puff, a potion and carved purple score digits" width="720" /></p>

OpenSpriteLab is the art-side companion to [OpenBone](https://github.com/UXCentury/open-bone):
you draw the item icons, UI frames, fonts and VFX here, then rig and animate them in OpenBone.

- **Parametric, non-destructive.** A sprite is a tree of shapes, strokes and effects, a bit like
  a CAD feature tree. Nothing gets baked into pixels, so you can change a bone's length, a gem's
  facet count, a slash's curve or a glow radius at any time and the sprite re-renders.
- **Hand-drawn look.** Pressure brush strokes with tapering, outside-aligned ink outlines, and a
  "wobble" on every line that makes it look inked by hand. Change the seed to get line boil
  between animation frames.
- **Game-art generators.** Bones, chains, claw slashes, card frames, faceted gems, clouds, sparks,
  and a chunky carved display font (0-9, A-Z, runes). Each one comes with shading details.
- **Layer effects.** Outline, glow, inner glow, drop shadow, bevel, gradient overlay, painterly
  noise, pen hatching, colour adjust, blur, and pixelate for a pixel-art look.
- **Animation.** `make_frames` duplicates a sprite N times, interpolates any parameter with easing,
  and can add line boil.
- **Game-ready export.** Transparent PNGs, plus texture atlases with TexturePacker-style JSON
  (works with Phaser, PixiJS, Godot and Unity importers). Frames named `name_01…` are grouped into
  `animations`, and the atlas can trim, pad, extrude and use power-of-two sizes.
- **Built for agents.** The MCP server exposes every editing operation as a tool, and `render`
  sends the agent a picture of its own work. The editor watches the same file, so you see the
  agent draw live and the agent sees your edits.

## Quick start

```bash
cargo run --release -p openspritelab            # the editor
cargo run --release -p osl-mcp                  # the MCP server (stdio)
cargo run --release -p openspritelab -- --help  # CLI: mcp | export | atlas
```

Linux needs the usual windowing libraries (X11 or Wayland, plus OpenGL). Projects are saved as
`.osl` files, which are readable JSON.

## Let an agent draw (MCP)

**Claude Code**

```bash
claude mcp add openspritelab -- /path/to/openspritelab mcp
```

**Claude Desktop / Cursor / any MCP client**

```json
{
  "mcpServers": {
    "openspritelab": { "command": "/path/to/osl-mcp" }
  }
}
```

By default the server edits `~/.openspritelab/live.osl`, which is also the file the editor opens
when you start it with no arguments. Open the editor, ask the agent for "a frost rune stone
icon set, 4 colours, packed into an atlas", and watch it draw. Pass `--file my.osl` to work on a
different project, or `--memory` to keep everything in memory.

Tools: `get_guide`, `new_project`, `open_project`, `save_project`, `get_project`, `get_node`,
`add_sprite`, `add_layer`, `add_shape`, `add_shapes`, `draw_stroke`, `update_node`, `set_effects`,
`delete_node`, `reorder_node`, `duplicate_node`, `apply_recipe`, `make_frames`, `render`,
`render_sheet`, `export_png`, `export_atlas`, `import_image`, `undo`, `redo`.

The agent guide is [crates/osl-mcp/src/guide.md](crates/osl-mcp/src/guide.md). It is also served as
the `openspritelab://guide` resource.

## The editor

| | |
|---|---|
| **V** select / move | click to pick the top item, drag to move, arrow keys nudge (Shift = 10 px) |
| **B** brush | draw with a mouse or pen: speed becomes pressure, with taper, wobble and an optional ink outline |
| **P** pen | click to add points; Enter makes a smooth closed shape, Shift+Enter an open line |
| **R**, **E**, ★ | rectangle, ellipse, star |
| generators | bone, chain, slash, frame, gem, cloud, sparks: drag a box to size them |
| **T** text | carved display text and digits |
| Inspector | every parameter of the selected item, layer, effect and sprite |
| Recipes menu | complete sprites in one click: bone, claw_slash, icon_tile, rune_stone, score_digits, chain, smoke_puff, potion |

Other shortcuts: Ctrl+Z / Ctrl+Shift+Z undo and redo, Ctrl+D duplicate, Del delete, mouse wheel
zoom, middle-drag or Space+drag pan, Ctrl+S save.

## Layout

```
crates/
  osl-core/   model, geometry + generators, stroke font, effects, tiny-skia renderer, atlas, editing ops, recipes
  osl-mcp/    MCP server (JSON-RPC 2.0 over stdio), osl-mcp binary
  osl-app/    egui/eframe editor, the openspritelab binary (also runs `mcp`, `export`, `atlas`)
examples/gallery.osl   every recipe in one project
```

The renderer is pure Rust (tiny-skia) with no GPU requirement, so the MCP server, the CLI and CI
all produce the same pixels as the editor.

```bash
cargo test -p osl-core
cargo run -p osl-core --example gallery -- out/   # render every recipe + an atlas
```

## License

MIT
