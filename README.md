<h1 align="center">OpenSpriteLab</h1>

<p align="center">
  <b>Open-source, Rust-native lab for hand-drawn 2D game sprites. Parametric like CAD, inked like a sketchbook, and drivable by an AI agent over MCP.</b>
</p>

<p align="center"><img src="docs/gallery.png" alt="Sprites made with OpenSpriteLab recipes: a flaming sword, a glossy slime, a purple magic portal, a comic impact burst, a rope-wrapped bone, a glowing red claw slash, a silver card frame around a starry blue tile, a glowing teal rune stone, a sagging chain, a billowing smoke puff, a glass potion and carved purple score digits" width="720" /></p>

OpenSpriteLab is the art-side companion to [OpenBone](https://github.com/UXCentury/open-bone):
you draw the item icons, UI frames, fonts and VFX here, then rig and animate them in OpenBone.

- **Parametric, non-destructive.** A sprite is a tree of shapes, strokes and effects, a bit like
  a CAD feature tree. Nothing gets baked into pixels, so you can change a bone's length, a gem's
  facet count, a slash's curve or a glow radius at any time and the sprite re-renders.
- **Hand-drawn look.** Pressure brush strokes with tapering, outside-aligned ink outlines, and a
  "wobble" on every line that makes it look inked by hand. Change the seed to get line boil
  between animation frames.
- **Traditional media.** Any stroke or shape can be drawn as pencil, chalk, charcoal, airbrush,
  marker or watercolor. An eraser cuts shapes out of a layer.
- **Clipping masks.** A layer marked `clip` only paints inside the layer below, which is how
  you add shading, stripes and wraps without spilling outside the form.
- **Paints like a human.** A raster brush engine with pressure, bristle/canvas/chalk texture,
  wet paint that mixes with what's underneath, and smudge, blend, glaze, light, glow and erase
  modes, with presets from oil and gouache to watercolor and airbrush. `paint_form` paints any
  shape the way an artist does: shadow mass, core shadow, reflected light, light planes,
  blending and a confident highlight, all as strokes that follow the form.
- **S-grade finish.** Smooth rendered volume under the brushwork (`form_light`), gemstones with
  light passing through them and caustic sparkles, bloom and sharpening as sprite-wide `post`
  effects, and 2× supersampled previews and exports.
- **Premium slot style.** Cut `jewel` stones (round, oval, cushion, marquise, pear, heart,
  trillion, emerald) with full facet maps and the pavilion refracted through the table;
  `outline_stack` (light lip, colour band, dark ink in one pass), `extrude` block depth,
  `sparkle` star glints, soft kicker rim lights, tinted bloom, lemon `slot_gold` and any-hue
  banded metal; per-item effect stacks; one-call styles (`apply_style`: gold, gem, letter,
  candy, magic…) and the `premium_gem`, `premium_coin`, `premium_crown`, `premium_orb` and
  `premium_letter` recipes. Technique notes: [docs/premium-style-notes.md](docs/premium-style-notes.md).
- **Materials, light and self-critique.** Give any item a `material` (gold, silver, gem,
  glass, jelly, velvet, wood, stone, pearl…) that owns its fill and lights it with a ramp,
  bevel, outline stack, specular and shadow. Set one key light per sprite (`set_light`) and
  every effect follows it. `critique_sprite` scores the art at full size and at 64 px and
  says what to fix, so an agent can reach premium quality from primitives alone. 3/4-view
  `box3` and `cylinder` primitives, light-aware warm ink outlines, satin gold, and `liquid` /
  `crystal` materials (nebula swirl + glitter) cover chests, coins, potions and orbs.
- **Premium detail.** SVG path shapes (Bézier curves and arcs) for any outline, 27 built-in
  emblems, polished **metal** materials (gold, silver, bronze, copper, steel, rose gold,
  obsidian) with banded reflections, glassy gloss, carved faceted gem faces, brilliant-cut
  diamonds, velvet cushions with piping and tassels, symbol frames, parametric gold scrollwork (`scroll`) and sparkle glints.
- **Game-art generators.** Bones, chains, claw slashes, card frames, faceted gems, clouds, sparks,
  flames, lightning, impact bursts, rings and shockwaves, swirls, leaves, and a chunky carved
  display font (0-9, A-Z, runes). Each one comes with shading details.
- **Layer effects.** Toon cel shading, rim light, outline, glow, inner glow, drop shadow, bevel,
  gradient overlay, gradient map (paint in grays, recolor to fire or ice), painterly noise, pen
  hatching, colour adjust, blur, and pixelate for a pixel-art look.
- **Animation.** `make_frames` duplicates a sprite N times, interpolates any parameter with easing,
  and can add line boil.
- **Game-ready export.** Transparent PNGs, plus texture atlases with TexturePacker-style JSON
  (works with Phaser, PixiJS, Godot and Unity importers). Frames named `name_01…` are grouped into
  `animations`, and the atlas can trim, pad, extrude and use power-of-two sizes.
- **Built for agents.** The MCP server exposes every editing operation as a tool, and `render`
  sends the agent a picture of its own work, optionally with a labelled coordinate grid and
  highlighted item bounds so it can place things precisely. The editor watches the same file, so you see the
  agent draw live and the agent sees your edits.

<p align="center"><img src="docs/hero_symbols.png" alt="Hero symbols painted by an AI agent through the MCP server: a goblet with a purple glass bowl on a velvet cushion, an open treasure chest with painted wood grain, gold bands and glowing coins, a jeweled crown on red velvet, and an emerald clover symbol in a ruby-studded gold frame" width="720" /><br/><sub><i>Painted by an AI agent (Claude Fable) entirely through the MCP tools: shapes, metal, painted brushwork and hand strokes. Project: <code>examples/hero/hero_symbols.osl</code>.</i></sub></p>

<p align="center"><img src="docs/slot_symbols.png" alt="Slot symbols made with the slot_symbol and jewel_cushion recipes: gold, silver, bronze, obsidian and rose-gold framed faceted gems with bolt, moon, trident, clover, seven, bell, skull and heart emblems, and a diamond, goblet, golden apple and crown on velvet cushions" width="720" /></p>

<p align="center"><img src="docs/painted.png" alt="Painted with paint_form: a red sphere, a golden apple and a purple velvet cushion, each modelled with visible oil brush strokes, wet blending and a highlight cluster" width="560" /></p>

<p align="center"><img src="docs/features.png" alt="Feature sheet: flame, lightning, comic POW burst, shockwave rings, purple swirl, leaves, a cel-shaded blob, a fire gradient map, and pencil, chalk, charcoal, airbrush, marker and watercolor strokes, plus a clipping mask with an erased hole" width="720" /></p>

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
`render_sheet`, `export_png`, `export_atlas`, `import_image`, `resize_sprite`, `paint`,
`paint_form`, `undo`, `redo`.

The agent guide is [crates/osl-mcp/src/guide.md](crates/osl-mcp/src/guide.md). It is also served as
the `openspritelab://guide` resource.

## The editor

| | |
|---|---|
| **V** select / move | click to pick the top item, drag to move, corner handles scale, the top knob rotates (Shift snaps 15°), arrow keys nudge (Shift = 10 px) |
| **B** brush | paint with raster brushes (oil, gouache, watercolor, airbrush, chalk, pencil, smudge, blender, glaze…) or the clean `vector` ink; draw with a mouse, pen or touch: tablet force (when the device reports it) or speed becomes pressure; taper, wobble, texture (ink, pencil, chalk, charcoal, airbrush, marker, watercolor), opacity, mirror symmetry, optional ink outline |
| **X** eraser | brush strokes that cut out of the layer |
| **I** eyedropper | pick a colour from the canvas |
| **P** pen | click to add points; Enter makes a smooth closed shape, Shift+Enter an open line |
| **R**, **E**, ★ | rectangle, ellipse, star |
| generators | bone, chain, slash, frame, gem, cloud, sparks, flame, lightning, burst, ring, swirl, leaf: drag a box to size them |
| **T** text | carved display text and digits |
| Inspector | every parameter of the selected item, layer, effect and sprite |
| 🖌 Paint form | paints the selected layer's shape with shadow, light and highlight strokes on a clipping layer |
| **S** stamp | icons, faceted gem faces, symbol frames, diamonds, cushions, glints, scrollwork |
| Recipes menu | complete sprites in one click: premium_gem, premium_coin, premium_crown, premium_orb, premium_letter, slot_symbol, jewel_cushion, flame_sword, slime, portal, impact, bone, claw_slash, icon_tile, rune_stone, score_digits, chain, smoke_puff, potion |
| ▶ play | previews `name_01…` frame sequences at the chosen fps |

Other shortcuts: Ctrl+Z / Ctrl+Shift+Z undo and redo, Ctrl+D duplicate, Del delete, mouse wheel
zoom, middle-drag or Space+drag pan, Ctrl+S save.

## Layout

```
crates/
  osl-core/   model, geometry + generators, stroke font, effects, tiny-skia renderer, atlas, editing ops, recipes
  osl-mcp/    MCP server (JSON-RPC 2.0 over stdio), osl-mcp binary
  osl-app/    egui/eframe editor, the openspritelab binary (also runs `mcp`, `export`, `atlas`)
examples/gallery.osl    every recipe in one project
examples/features.osl   one sprite per shape, texture and effect
```

The renderer is pure Rust (tiny-skia) with no GPU requirement, so the MCP server, the CLI and CI
all produce the same pixels as the editor.

```bash
cargo test -p osl-core
cargo run -p osl-core --example gallery -- out/            # render every recipe + an atlas
cargo run -p osl-core --example features -- features.png  # feature contact sheet
```

## License

MIT
