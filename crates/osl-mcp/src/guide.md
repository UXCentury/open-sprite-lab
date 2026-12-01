# OpenSpriteLab guide (for agents)

OpenSpriteLab makes hand-drawn-looking 2D game art (items, icons, UI, VFX, fonts) as
**parametric, non-destructive** documents. Nothing is baked: every shape, stroke and
effect keeps its parameters, so you (or the human in the editor) can change anything later.

## Model

```
project
└─ sprite      one game asset or one animation frame: width × height px, transparent
   └─ layer    blend (normal|multiply|screen|overlay|add|…), opacity, effects[]
      └─ item  shape + style + transform
```

- Coordinates are pixels, origin top-left, y down. Item shapes are centered on the
  item's transform (`x`, `y`, `rotation` in degrees clockwise, `scale`).
- Ids look like `sprite_1`, `layer_2`, `item_3`. A sprite can also be addressed by name.
- Every edit is saved to the live file, and the OpenSpriteLab editor shows it live.

## Shapes (`shape.type`)

| type | params | good for |
|---|---|---|
| rect | w, h, radius?, chamfer? | tiles, panels, bars (chamfer = cut corners) |
| ellipse | rx, ry | orbs, eyes, shadows |
| polygon | sides, radius, inner_radius? (star) | stars, badges |
| path | points [[x,y]], closed?, smooth? | any silhouette; smooth = Catmull-Rom curve |
| stroke | points [[x,y,pressure]], width, taper_start?, taper_end? | brush/ink lines, hair, cracks, ropes |
| bone | length, thickness, knob? | cartoon bones |
| chain | points, link_length, link_width, thickness, smooth? | chains along a path |
| slash | length, width, count?, spacing?, curve? | claw/sword slash VFX (glowing core detail) |
| frame | w, h, thickness, chamfer?, ornaments? | card/inventory frames |
| gem | radius, sides?, irregularity?, aspect?, seed? | crystals, rune stones (auto facets + sparkle) |
| cloud | w, h, lumps?, seed? | smoke, dust, clouds |
| sparks | count, rx, ry, size, kind (diamond\|dot\|shard), seed? | particles, blood, debris |
| text | text, size, weight?, spacing? | chunky carved digits/letters: 0-9 A-Z : . ! - + / % and runes ᚠ ᛏ ᚢ ᛉ ᚱ ᛟ |
| image | path, w, h | imported PNGs |

Generator shapes (bone, chain, slash, frame, gem, cloud, text) include shading
*details* (highlights, facets, cores) that follow the fill color. `style.details: false` hides them.

## Style

```json
{"fill": "#e9dcbd", "stroke": {"color": "#241a12", "width": 3}, "wobble": 1.2, "seed": 0, "opacity": 1}
```

- `fill`: hex (`#rgb`, `#rrggbb`, `#rrggbbaa`), or a gradient in item-local coords:
  `{"linear": {"from": [0,-50], "to": [0,50], "stops": [[0,"#ff9cf5"],[1,"#6d1fc4"]]}}`,
  `{"radial": {"center": [0,0], "radius": 80, "stops": [...]}}`. `null` = no fill.
- `stroke`: an ink outline *outside* the silhouette (overlaps don't show seams).
- `wobble`: hand-drawn jitter in px. 0 = clean vector; 0.8–2 = inked by hand; 3+ = sketchy.
  Change `seed` to redraw the same line differently (line boil).
- Omit `style` and each shape gets an art-directed default look.

## Layer effects (applied in order)

| type | params |
|---|---|
| outline | color, width — one ink line around everything on the layer |
| glow | color, radius, strength? — behind (VFX, magic) |
| inner_glow | color, radius, strength? |
| drop_shadow | color, dx, dy, blur? |
| bevel | size, angle? (120 = light from top-left), strength?, highlight?, shadow? — volume |
| color_overlay | paint (sprite coords), mode? normal\|multiply\|screen\|overlay\|add\|soft_light, opacity? |
| noise | amount, scale?, seed? — painterly grain |
| hatch | color?, spacing?, angle?, coverage? — pen hatching on the shadow side |
| color_adjust | hue?, saturation?, brightness?, contrast? |
| blur | radius |
| pixelate | size, colors? (levels per channel) — pixel-art look |

Tip: put the ink outline as an `outline` effect on a layer when several shapes should
read as one silhouette; use `style.stroke` when each piece needs its own line.

## Recipes

`apply_recipe` builds a whole sprite from ordinary editable pieces:
bone, claw_slash, icon_tile, rune_stone, score_digits, chain, smoke_puff, potion.
Use them as a starting point, then `get_node` / `update_node` to art-direct.

## Workflow that works

1. `add_sprite` (e.g. 256×256 for an item icon, 512 for VFX).
2. Block in big shapes on a "base" layer; add details on layers above.
3. Give volume with layer effects: `bevel` + `drop_shadow`, or `glow` for VFX.
4. `render` after every few steps and look. Fix proportions with `update_node`.
5. Animate: `make_frames` with `boil: true` and/or `tracks`.
6. `export_png` or `export_atlas` (PNG + JSON for Phaser/PixiJS/Godot/Unity).

Color advice for game readability: a dark ink (not pure black) 2–4 px at 256 px,
a light top-left highlight, a cooler darker shadow, saturated accents only where the
eye should go.
