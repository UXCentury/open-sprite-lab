<h1 align="center">OpenSpriteLab</h1>

<p align="center">
  <b>Open-source editor for hand-drawn 2D game sprites. Parametric like CAD, inked like a sketchbook, and an AI can draw in it with you.</b>
</p>

<p align="center"><img src="docs/editor.png" alt="The OpenSpriteLab editor: a tool strip on the left, a gold goblet on a purple velvet cushion on the canvas, Colour, Properties and Layers panels in the middle, and the AI chat pane on the right with suggested prompts" width="900" /></p>

OpenSpriteLab is for the art that games need in quantity: item icons, slot symbols, UI frames,
fonts and VFX. You draw with brushes and shapes the way you would in Photoshop, but every shape
stays editable, so you can change a gem's facet count or a glow radius at any time and the
sprite re-renders. You can also hand the work to an AI, either in the built-in chat or from
Claude Code, Cursor or any other MCP client, and watch it draw on the same canvas.

It is the art-side companion to [OpenBone](https://github.com/UXCentury/open-bone): draw the
pieces here, then rig and animate them there. Written in Rust, MIT licensed.

## Install

Download the build for your system from the
[latest release](https://github.com/UXCentury/open-sprite-lab/releases/latest): Linux (x86-64),
Windows (x86-64) and macOS (Apple Silicon and Intel). Each archive holds the editor
(`openspritelab`), the standalone MCP server (`osl-mcp`), this README and the license. Unpack
it and run `openspritelab`.

The builds are not signed yet. On macOS, clear the download quarantine once with
`xattr -d com.apple.quarantine openspritelab osl-mcp`; on Windows, choose **More info › Run
anyway** if SmartScreen asks.

### Build from source

```bash
git clone https://github.com/UXCentury/open-sprite-lab
cd open-sprite-lab
cargo run --release -p openspritelab
```

You need a recent stable Rust toolchain. On Linux you also need the usual windowing libraries:

```bash
sudo apt install libxkbcommon-dev libwayland-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxcb-xinput-dev libgl1-mesa-dev
```

Projects are saved as `.osl` files, which are readable JSON. To see what the engine can do, open
`examples/gallery.osl` or `examples/hero/hero_symbols.osl`.

## The editor

The layout will feel familiar if you have used Photoshop: tools on the left, an options bar on
top, panels on the right, and a status bar. Every panel can be moved, docked or closed, and
**View › Panels** brings it back.

- **Tools.** Move, marquee, lasso and magic wand selections, a pressure brush, eraser, paint
  bucket with gap closing, gradient, eyedropper with a pixel loupe, pen, shapes, carved text,
  stamps and rulers. Slots with more than one tool open on a click in their corner, a
  right-click or a long press.
- **Generators.** Drag out a gem, bone, chain, card frame, cloud, leaf, flame, lightning bolt,
  impact burst, ring, swirl, sparks or claw slash. Each one stays a set of parameters you can
  change later, and the shape is previewed live while you drag.
- **Layers.** Thumbnails, groups as folders, drag and drop to reorder layers, groups and
  single items, visibility and lock toggles, blend modes, opacity, masks and clipping, with
  badges that show which layers have effects, masks or clipping.
- **Brushes.** A raster brush engine with pressure (tablet force, or speed with a mouse),
  bristle, canvas and chalk texture, and wet paint that mixes with what's underneath. Presets
  run from oil and gouache to watercolor, airbrush, pencil, smudge and glaze. Rulers and
  mirror symmetry snap your strokes.
- **Timeline.** Sprites named `name_01`, `name_02`, … form an animation. Play it, use the light
  table (onion skin), and export it as a GIF or APNG.
- **Recipes.** Complete sprites in one click: premium gem, coin, crown, orb and letter, slot
  symbol, jewel cushion, flaming sword, slime, portal, impact, bone, claw slash, icon tile, rune
  stone, score digits, chain, smoke puff and potion.

Shortcuts: **V** move, **M** marquee, **L** lasso, **W** magic wand, **B** brush, **Shift+X**
eraser, **X** swap colours, **G** fill, **I** eyedropper, **P** pen, **U** rectangle,
**E** ellipse, **T** text, **S** stamp, **Ctrl+L** chat. Also Ctrl+Z / Ctrl+Shift+Z undo and
redo, Ctrl+D duplicate, Del delete, Ctrl+S save, mouse wheel zoom, and middle-drag or
Space+drag to pan.

## Draw with AI

### The built-in chat

Press **Ctrl+L** (or click **Chat** in the top right) and say what you want: "add a glowing
blue gem in the middle", "make this read better at small size", "a 256×256 wooden shield with
an iron rim". The AI works on the open project with the editor's own tools, and it can look at
its renders to check its work. Every message keeps a checkpoint: **Undo all** reverts
everything the AI did for that message, and the restore button on any of your messages
puts the project back to how it was before it. Older
conversations stay in the chat history.

Set it up in **Agent › Connections…**:

- **Claude.** Paste an Anthropic API key, or set `ANTHROPIC_API_KEY`.
- **Any OpenAI-compatible endpoint.** OpenAI, OpenRouter, or a local model in Ollama or LM
  Studio. The model has to support tool calling.
- **ElevenLabs images (optional).** Lets the AI generate a picture and place it in the sprite,
  with the background removed.
- **Other MCP servers (optional).** Their tools become available to the chat.

Keys are stored on your machine and sent only to the service they belong to.

### Claude Code, Cursor and other MCP clients

OpenSpriteLab also runs as an MCP server, so an agent outside the editor can draw. The editor
watches the same file, so you see the agent draw live and the agent sees your edits.

**Claude Code**

```bash
claude mcp add openspritelab -- /path/to/openspritelab mcp
```

**Claude Desktop, Cursor or any MCP client**

```json
{
  "mcpServers": {
    "openspritelab": { "command": "/path/to/openspritelab", "args": ["mcp"] }
  }
}
```

By default the server edits `~/.openspritelab/live.osl`, which is also the file the editor
opens when you start it with no arguments. Pass `--file my.osl` to work on another project, or
`--memory` to keep everything in memory.

`render` sends the agent a picture of its own work, optionally with a labelled coordinate grid
and highlighted item bounds so it can place things precisely, and `critique_sprite` scores the
art at full size and at 64 px and says what to fix. The agent guide is
[crates/osl-mcp/src/guide.md](crates/osl-mcp/src/guide.md); it is also served as the
`openspritelab://guide` resource.

<details>
<summary>All MCP tools</summary>

- **Project:** `get_guide`, `new_project`, `open_project`, `save_project`, `get_project`,
  `get_node`, `undo`, `redo`
- **Building:** `add_sprite`, `add_layer`, `add_shape`, `add_shapes`, `draw_stroke`, `paint`,
  `paint_form`, `apply_recipe`, `import_image`, `clean_image`, `resize_sprite`
- **Editing:** `update_node`, `delete_node`, `duplicate_node`, `reorder_node`, `group_layers`,
  `update_group`
- **Look:** `set_effects`, `set_material`, `set_light`, `apply_style`
- **Animation:** `make_frames`, `add_frame`, `delete_frame`, `get_animations`, `set_animation`,
  `export_animation`
- **Checking and export:** `render`, `render_sheet`, `critique_sprite`, `export_png`,
  `export_atlas`

</details>

<p align="center"><img src="docs/hero_symbols.png" alt="Hero symbols painted by an AI agent through the MCP server: a goblet with a purple glass bowl on a velvet cushion, an open treasure chest with painted wood grain, gold bands and glowing coins, a jeweled crown on red velvet, and an emerald clover symbol in a ruby-studded gold frame" width="720" /><br/><sub><i>Painted by an AI agent (Claude Fable) entirely through the MCP tools: shapes, metal, painted brushwork and hand strokes. Project: <code>examples/hero/hero_symbols.osl</code>.</i></sub></p>

### Removing backgrounds from AI images

Image generators often put the subject on a flat colour, a gradient or a fake checkerboard.
OpenSpriteLab removes it: tick **Remove background on import**, or right-click a placed image
and choose **Remove background**. It reads the background from the image border (including
both checkerboard colours), follows gradients, unmixes anti-aliased edges so there is no grey
fringe, drops stray specks and trims the result. The original file is kept next to a
`.clean.png`.

<p align="center"><img src="docs/clean.png" alt="Before and after: an AI-generated fantasy sword on a flat grey background with a soft shadow, and the same sword cut out cleanly on a transparent checkerboard" width="720" /></p>

## The art engine

<p align="center"><img src="docs/gallery.png" alt="Sprites made with OpenSpriteLab recipes: a flaming sword, a glossy slime, a purple magic portal, a comic impact burst, a rope-wrapped bone, a glowing red claw slash, a silver card frame around a starry blue tile, a glowing teal rune stone, a sagging chain, a billowing smoke puff, a glass potion and carved purple score digits" width="720" /></p>

- **Parametric and non-destructive.** A sprite is a tree of shapes, strokes and effects, a bit
  like a CAD feature tree. Nothing is baked into pixels until you export.
- **Hand-drawn look.** Pressure strokes with tapering, outside-aligned ink outlines, and a
  wobble on every line. Change the seed to get line boil between animation frames. Any stroke
  or shape can be drawn as pencil, chalk, charcoal, airbrush, marker or watercolor.
- **Paints like a person.** `paint_form` paints a shape the way an artist does: shadow mass,
  core shadow, reflected light, light planes, blending and a confident highlight, all as
  strokes that follow the form.
- **Materials and light.** Give an item a `material` (gold, silver, bronze, gem, glass, jelly,
  velvet, wood, stone, pearl, liquid, crystal…) and it gets its fill, shading ramp, bevel,
  outline, specular and shadow. One key light per sprite, and every effect follows it.
- **Premium slot style.** Cut `jewel` stones (round, oval, cushion, marquise, pear, heart,
  trillion, emerald) with full facet maps, layered outlines, extruded block depth, sparkle
  glints, rim lights, tinted bloom and banded metal; one-call styles (`apply_style`: gold, gem,
  letter, candy, magic…). Technique notes: [docs/premium-style-notes.md](docs/premium-style-notes.md).
- **Detail.** SVG path shapes, 27 built-in emblems, 3/4-view boxes and cylinders, symbol frames,
  gold scrollwork, velvet cushions with piping and tassels, and a chunky carved display font
  (0-9, A-Z, runes).
- **Layer effects.** Toon cel shading, rim light, outline, glow, inner glow, drop shadow, bevel,
  gradient overlay, gradient map (paint in grays, recolour to fire or ice), painterly noise,
  pen hatching, colour adjust, blur, and pixelate for a pixel-art look. Clipping layers shade
  inside the layer below without spilling.

<p align="center"><img src="docs/slot_symbols.png" alt="Slot symbols made with the slot_symbol and jewel_cushion recipes: gold, silver, bronze, obsidian and rose-gold framed faceted gems with bolt, moon, trident, clover, seven, bell, skull and heart emblems, and a diamond, goblet, golden apple and crown on velvet cushions" width="720" /></p>

<p align="center"><img src="docs/painted.png" alt="Painted with paint_form: a red sphere, a golden apple and a purple velvet cushion, each modelled with visible oil brush strokes, wet blending and a highlight cluster" width="560" /></p>

<p align="center"><img src="docs/features.png" alt="Feature sheet: flame, lightning, comic POW burst, shockwave rings, purple swirl, leaves, a cel-shaded blob, a fire gradient map, and pencil, chalk, charcoal, airbrush, marker and watercolor strokes, plus a clipping mask with an erased hole" width="720" /></p>

## Export

Transparent PNGs, and texture atlases with TexturePacker-style JSON that the Phaser, PixiJS,
Godot and Unity importers read. Frames named `name_01…` are grouped into `animations`, and the
atlas can trim, pad, extrude and use power-of-two sizes. Animations export as GIF or APNG.
Exports render at 2× and downsample, so edges stay clean.

Everything is also available from the command line:

```bash
openspritelab export art.osl out/               # every sprite to out/<name>.png
openspritelab atlas art.osl atlas.png           # atlas.png + atlas.json
openspritelab anim art.osl coin coin.gif --fps 12 --loop ping_pong
openspritelab --help
```

## Project layout

```
crates/
  osl-core/   model, geometry + generators, effects, tiny-skia renderer, atlas, background removal, recipes
  osl-mcp/    MCP server (JSON-RPC 2.0 over stdio), also the standalone osl-mcp binary
  osl-app/    egui editor, the openspritelab binary (also runs mcp, export, atlas, anim)
examples/gallery.osl    every recipe in one project
examples/features.osl   one sprite per shape, texture and effect
examples/hero/          symbols an AI agent painted through MCP
```

The renderer is pure Rust (tiny-skia), so the MCP server, the CLI and CI produce the same
pixels as the editor. The editor can optionally draw the canvas on the GPU (**View › GPU
canvas**, experimental).

```bash
cargo test --workspace
cargo run -p osl-core --example gallery -- out/            # render every recipe + an atlas
cargo run -p osl-core --example features -- features.png  # feature contact sheet
```

## License

MIT
