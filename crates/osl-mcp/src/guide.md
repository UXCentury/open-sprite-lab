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
| flame | w, h, tongues?, seed? | fire (origin = base, grows up; hot cores built in) |
| lightning | length, width, branches?, seed? | bolts with forks and a white core |
| burst | radius, inner_radius?, spikes?, seed? | comic impact / starburst |
| ring | radius, thickness, sweep? (360), start? | shockwaves, halos; sweep < 360 = tapered crescent arc |
| beads | radius, size, count, sweep? (360), start? | circle of round beads `size` across: beaded coin borders, pearl strings, rivet circles |
| swirl | radius, width, arms?, turns? | vortex, portal, wind |
| leaf | length, width, curve?, vein? | leaves, feathers, petals, blades |
| svg | d (SVG path data), center? (true), even_odd?, scale? | **anything**: Bézier/arc outlines for goblets, crowns, weapons, creatures |
| icon | name, size | built-in emblems: bolt, moon, star, heart, trident, crown, sword, shield, bell, cherry, seven, apple, goblet, leaf, drop, coin, skull, eye, diamond, horseshoe, clover, spiral, flame, key, gem, rune |
| facet | sides, radius, table? (0.55), contrast?, rotate? | cut gem face: girdle step, kite + star facets, bright table, crisp light/dark cut lines. `rotate` turns the outline while the light stays top-left (use it instead of the item's rotation) |
| jewel | cut (round\|oval\|cushion\|marquise\|pear\|heart\|trillion\|emerald), w, h?, table? (0.52), contrast? (1), fire? (0.5), seed? | **S-grade cut gemstone**, front view: table, star, kite and upper-girdle facets, the pavilion reflected through the table (dark arrows, bow-tie on elongated cuts), girdle lip, window reflection and spectral fire, all shaded from the fill color. Put the `gem` style on it. `mains` (default 8): 6 gives fewer, bigger, bolder facets with a big alternating pavilion, the read at 64 px |
| box3 | w, h, depth? (24), lid? (none\|flat\|dome), lid_h?, planks? | box in 3/4 view: front face centered on the origin, a side face receding up-right by `depth`×(0.62, −0.5), and a flat or barrel-vault lid (dome = vault + arched end cap). Faces are pre-shaded and plank seams drawn, so a material (wood, gold) keeps them readable. Chests, crates, heel caps. Same spec with `part: bands`, `bands: [x fractions of w]`, `band_w`: metal straps running down the front and curving over the dome band by band, plus a rim band on the lid seam and an arched band round the end cap; give it the gold material |
| flask | r, squash? (0.86), neck_w?, neck_h?, lip?, wall?, level? (0.62), part? (glass) | round potion flask, origin at the bulb center; the neck flows into the bulb through a smooth fillet. Build a potion by repeating the same spec with `part`: `liquid` (layer under the glass, `liquid` material), `surface` (the liquid's top ellipse: lighter disc with a bright meniscus), `glass` (`glass` material), `lip` (thick rolled rim), `cork` (seated in the neck, `wood` material), `shine` (curved window reflection: fill white at ~70% on a layer above the glass) |
| crown | w, h, points? (3), tips?, band?, curve? (0.08), dip? (0.55), part? (all) | royal crown emblem: triangular points with slightly concave flanks and V valleys, ball tips, curved band. Give `body`, `band` and `tips` their own items, each with a `relief` effect, so the crown stands off the field (coin stamps, badges) |
| curl | h, bend? (0.25), wave? (1), curl?, start_curl?, width?, taper? (0.55), ball_start?, ball_end? | curled scroll / bracket: a tapered ribbon down `h`, bowed by `bend`×h (`wave` 1 = C, 2 = S), spiral volutes at either end, ball knobs. Stand legs, brackets, handles |
| streak | w, h, turns? (2), width?, seed? | glowing S-swirl ribbon with tapered ends, winding up through w × h (potion swirls, magic trails, energy wisps). Give it the `energy` material on a clip layer (`blend: screen`) above the liquid / orb it lives in |
| cylinder | rx, ry, h, ridges?, taper? (1), open? | cylinder from slightly above: top ellipse at y = −h/2. Rotate −90 for a coin seen at an angle (face on the left, thick reeded edge on the right); also corks, pedestals, collars. `taper` = bottom radius / top radius: below 1 a cup or bowl, above 1 a flared foot. `open`: no top face; the top edge follows the front rim, so an orb on a layer below sits inside the cup |
| badge | sides, radius, thickness, corner?, ornaments? | symbol frame ring (3 triangle, 4 rhombus, 6 hexagon…) |
| diamond | width, seed? | brilliant-cut diamond, 3/4 view, with sparkle |
| cushion | w, h, trim?, tassels? | velvet pillow with piping and tassels (fill = velvet) |
| glint | size, rays? (4 or 8) | sparkle star; put a `glow` on its layer |
| coin | radius, tilt? (0 face-on … 0.9 edge-on), thickness? | self-lit gold coins with rim, reeded edge and emblem; piles stay distinct |
| scroll | w, h, curl? (1.5 turns), mirror? (true), style? (clasp\|corner\|flourish), leaves? (2), spread? (0), weight? (1) | gold scrollwork / filigree: C-scrolls ending in spiral volutes, hooked tendrils and acanthus lobes around a center piece. Origin = top-center attachment point, the design hangs below (rotate 180 for a crest). `spread` raises the wings: 0 for a flat edge, 45 to hug a 90° corner. `clasp` has a round bezel at (0, 0.13·w) for a jewel. Render with `metal` |
| image | path, w, h | imported PNGs |

Any item can carry its own `effects` (same objects as layer effects): pass `effects` to
`add_shape` / `add_shapes` or patch them with `update_node`. They apply to that item alone
before it joins the layer, e.g. three jewels on one band, each with its own glow and glints.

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
- `texture`: traditional-media look for that item: `pencil`, `chalk`, `charcoal`, `soft`
  (airbrush), `marker`, `watercolor`. Empty = clean ink.
- `erase: true` cuts the item's shape out of its layer (eraser).
- When you pass a `style`, it is merged onto the shape's default look **except the ink
  outline**: you only get a `stroke` if you include one.
- Omit `style` and each shape gets an art-directed default look.

## Layers

`blend` (normal, multiply, screen, overlay, add…), `opacity`, and `clip: true` to make a
**clipping mask**: the layer only paints inside the pixels of the nearest non-clipped layer
below. This is how you shade, pattern or add stripes to a form without spilling outside it.

## Fill and gradients (paint bucket, gradient tool)

Ink the line art first (strokes, paths, `stroke` outlines), then colour it like a comic
artist with `fill`: it floods the region around a point and adds the result as an ordinary
vector item: an even-odd `svg` path traced from the region, named "Fill". It stays editable:
recolour it with `update_node` `{"style":{"fill":…}}`, give it effects or a material, delete it.

```json
{"target":"layer_color","x":120,"y":96,"color":"#f2c14e","refer":"layer_lines","gap":3}
```

- `refer`: what the fill looks at to find edges. `"layer"` (default) = the target layer's own
  pixels; `"all"` = everything visible on the sprite; a layer id = that layer only. The
  Clip Studio setup: line art on a top layer, `fill` onto a colour layer below with
  `refer: <line layer>`.
- `tolerance` 0..1 (0.1): how different a pixel's colour may be and still count as inside.
- `gap` px (0): close openings in the line art up to this wide. Sketchy lines usually need 2–4.
- `expand` px (1): area scaling. It grows the fill under the lines' soft edge so no light halo shows
  (negative shrinks it).
- `leftovers` px² (12): also fill the small specks the flood skipped (stray AA pixels, dots).
- On the same layer as the lines the fill is inserted *under* them (directly above whatever
  filled shape is under the point, so re-filling a region covers the old fill).
- `paint` instead of `color` fills with a gradient object (see Style).

`gradient` is the drag-a-gradient tool: `from` → `to` in sprite px, `kind` `linear` (default)
or `radial` (centred on `from`), `colors` spread evenly (one colour fades to transparent) or
explicit `stops`.
- `target` = an item: the gradient becomes its fill (mapped into the item's local space).
- `target` = a layer: a new **clipping layer** right above it gets a full-canvas gradient rect,
  so the gradient only shows on that layer's pixels. Add `"blend":"multiply"` for shading, or
  `"blend":"screen"` / `"add"` for light, plus `opacity`.
- `target` = a sprite: a new top layer (backgrounds, sky).

## Painting like a human (raster brushes)

Vector shapes give clean silhouettes; **paint gives life**. The `brush` item holds real
brush strokes rendered as dabs: pressure changes size/opacity, bristle/canvas/chalk texture,
and *wet paint* that picks up and mixes with what is already on the layer.

- `paint {target, color, brush, strokes: [[[x,y,pressure?],...], ...], humanize}`.
  `stabilize: 0..1` smooths noisy/shaky points (lazy-rope stabilizer, the same one as the
  editor's Stabilizer slider); the stroke still ends at its last point.
  `brush` is a preset (round, ink, hair, soft, oil, gouache, watercolor, chalk, pencil,
  smudge, blender, glaze, light, glow, eraser) or `{preset, size, opacity, flow, hardness,
  wet, texture, mode, ...}`. With `humanize` (default 1) you can give just a few points: the
  stroke gets a natural pressure curve, taper and a slight hand wobble.
- `paint_form {mask, shadow, light, highlight, reflect?, brush, direction, ...}`: the
  painter's workflow in one call. It reads the silhouette of `mask`, models its volume and
  paints passes of strokes that follow the form: shadow mass → core shadow → reflected light →
  light planes → blending → one confident highlight cluster. Strokes land on a new clipping
  layer above the mask, so nothing spills.

- **Symmetry**: `paint {..., symmetry: {mode, segments?, mirror?, center?, angle?}}` repeats
  every stroke like the editor's symmetry ruler, so you draw one side and get the rest exact:
  `mirror` (across a vertical axis; `angle` turns the axis, 90 = top/bottom), `mirror_both`
  (4 quadrants), `radial` with `segments` 2..32 (`mirror: true` also mirrors inside each segment:
  kaleidoscope, mandalas, snowflakes, rosettes). `center` defaults to the sprite middle.
  The copies are made after `humanize`, so both halves wobble the same way. Example: a
  symmetric shield crest — `{mode: "mirror"}` and only paint the left half; an 8-petal
  rosette — `{mode: "radial", segments: 8, mirror: true, center: [64, 64]}` and paint one
  half-petal. Batch groups inherit a top-level `symmetry`.
- The editor also has rulers (line, curve, concentric, perspective) that strokes snap to; they
  live in the sprite's `guides` field and never render. Agents usually just pass exact points.

Tips: `paint` takes `batch: [{color, brush, strokes}, ...]` for many colors in one call.
`add_layer {above: layer_id}` inserts a layer (e.g. a clip paint layer) right above another.
`light`-mode strokes on an empty clip layer lay down translucent light; for strong light on a
separate layer use normal paint with the layer's `blend: "screen"` or `"add"`.

How an artist would use it:
1. Block in the silhouette with a vector shape (svg / path / ellipse) filled with the **midtone**.
2. `paint_form` on that layer with a darker, hue-shifted shadow color and a warm light color.
3. Refine by hand with `paint`: accents with small `gouache`/`ink` strokes, soften with
   `blender`, push depth with `glaze`, add sparkle with `light`/`glow`.
4. For metal, keep the crisp `metal` effect and glaze brushwork over it at ~50% layer opacity.

`paint_form` lays a smooth `form_light` base on the mask layer first (`base: true`), then
strokes at `stroke_opacity` (0.55): the gradient carries the form, the strokes carry the hand.

`slot_symbol` and `jewel_cushion` use this painted pipeline by default (`style: "painted"`).

## Masks and clipping

- `mask {layer, action, region?, feather?, start?}` puts a **non-destructive layer mask** on a
  layer: `hide` / `reveal` a `region`, or `new` (start `visible` | `hidden`), `invert`,
  `enable`, `disable`, `clear`, `remove`. The mask is applied before the layer's effects, so
  outlines and glows follow the cut. Use it to carve a notch, hide part of a shape behind
  another, or fade a layer out (`feather`).
- `clip` on `add_shape` / `paint` keeps that item **inside a region**: shading strokes that
  must not spill out of a gem facet, a highlight that stays in its band.
- Regions (sprite px, even-odd, so holes work): `{rect: [x,y,w,h]}`, `{ellipse: [cx,cy,rx,ry]}`,
  `{polygon: [[x,y],...]}`, `{polygons: [[[x,y],...], ...]}`.
- A clipping *layer* (`clip: true` on the layer) is still the right tool when everything on a
  layer should stay inside the layer below.

## The S-grade finish

- Sprites have `post` effects applied to the final image: set
  `update_node {id: sprite, patch: {post: [{type: bloom}, {type: sharpen, amount: 0.4}]}}`.
- Previews and exports are 2× supersampled automatically.
- Gems: `jewel` (or `facet`) + the `gem` style; no fake gloss.
- Outlines are a stack, not one line: light inner lip → saturated band → dark ink (`outline_stack`).
- Gold is lemon-yellow with orange-red troughs (`slot_gold`), not brown; let `sparkle` and a
  `warm` finish put the last 5% of shine on it.
- Values: keep gems luminous (light table, glow on the far side); shadows hue-shifted, never gray.

## Layer effects (applied in order)

| type | params |
|---|---|
| outline | color, width — one ink line around everything on the layer |
| glow | color, radius, strength? — behind (VFX, magic) |
| inner_glow | color, radius, strength? |
| drop_shadow | color, dx, dy, blur? |
| bevel | size, angle? (120 = light from top-left), strength?, highlight?, shadow? — volume |
| color_overlay | paint (sprite coords), mode? normal\|multiply\|screen\|overlay\|add\|soft_light, opacity?, fit? — with `fit: true` the paint's coords are 0..1 across the layer's visible bounds (`from [0,0] to [0,1]` = top-to-bottom whatever the layout) |
| noise | amount, scale?, seed? — painterly grain |
| hatch | color?, spacing?, angle?, coverage? — pen hatching on the shadow side |
| color_adjust | hue? (degrees), saturation? (multiplier, 1 = unchanged), brightness? (added, -1..1), contrast? (multiplier, 1 = unchanged) — small steps: 1.1–1.2 is already strong |
| cel_shade | shadow?, highlight?, angle?, amount?, softness? — toon shading bands from the form's volume |
| rim_light | color, width, angle?, softness? (0..1), strength? — bright edge on the lit side; aim it opposite the key light (angle 300–320) with softness 0.7+ for a colored kicker / back light |
| outline_stack | rings: [{color, width, inner?, bottom?}], light? (0), angle? (120) — several outlines in one pass, listed from the silhouette outward. The slot-art stack is a light `inner` lip, a saturated band (`bottom` = vertical gradient), then a dark ink. `light` 0..1 varies the outer weight with the key light: thin where the edge faces the light, heavy on the shadow side (materials use 0.5) |
| nebula | color?, core?, arms? (2), twist? (1), scale? (1), amount? (1), seed? — spiral galaxy / swirling wisps added as light inside the form (crystal balls, potions, magic); arms 0 = loose wisps |
| core | color? (white), width? (3), strength? (1) — white-hot middle of a form, strongest farthest from its edges (beams, streaks, lightning) |
| glitter | count? (12), size? (6), color?, seed? — tiny scattered stars and dots inside the form |
| extrude | dx?, dy? (6), color, far? — solid 3D depth behind the form (title letters, chunky badges); a contrasting hue (magenta under gold) pops |
| sparkle | count? (4), size? (14), color?, threshold? (0.78), seed? — 4-ray star glints with a halo on the hottest highlights |
| fresnel | center? (0.25), width? (16) — see-through middle, dense rim (glass, bubbles, ice, soap film) |
| gradient_map | stops — recolor by brightness (paint fire/ice/poison in grays, then map) |
| form_light | shadow?, light?, highlight?, angle?, elevation?, size?, occlusion?, specular?, shininess?, amount? — smooth rendered volume (the painter's blocked-in gradient) |
| gemstone | angle?, glow?, sparkles?, seed? — transparent stone: light exits as a glow on the far side, caustic sparkles, darker lit-side facets |
| bloom | threshold?, radius?, strength?, tint? — bright pixels glow beyond themselves; `tint` colors the light (warm gold, violet magic) |
| sharpen | amount?, radius? — crisp finish |
| emboss | size, profile (chisel\|smooth\|dome\|ridge), depth?, angle?, elevation?, highlight?, shadow?, specular?, shininess?, inset? — rendered 3D bevel with specular; `inset: true` engraves |
| relief | size, depth? (1), angle?, elevation?, highlight?, shadow?, specular? (0.8), width? (0.45 size), wall?, blur? (1.2 size), soft? — stamped relief raised off a metal field (coin crowns, medal portraits, embossed logos): rounded bevel lit from the light, plus a tight dark side wall and a soft shadow cast away from it. Put it on the motif's items after their material; `set_light` turns all of it |
| inner_shadow | color, dx?, dy?, blur? — recess / engraving / socket shading |
| metal | preset (gold, slot_gold, pale_gold, silver, polished_silver, bronze, copper, steel, rose_gold, pink_gold, obsidian) or ramp, or `color` + `bands` (2–5) to generate a banded ramp from any hue; profile? (chisel\|smooth\|dome\|ridge — ridge = raised rim with a groove, great for coins and bezels), specular?, size?, angle?, detail? — polished metal with banded reflections |
| gloss | opacity?, inset?, height? — glassy highlight across the top |
| texture | kind (wood \| stone \| fabric \| leather \| brushed), scale?, angle?, amount?, color?, seed? — procedural material grain |
| blur | radius |
| pixelate | size, colors? (levels per channel) — pixel-art look |

Tip: put the ink outline as an `outline` effect on a layer when several shapes should
read as one silhouette; use `style.stroke` when each piece needs its own line.

## Materials, light and self-critique (draw premium art from primitives)

**Materials.** Give any item `material: "gold"`, either in `add_shape` / `add_shapes` or with
`set_material {target: item|layer, material, color?, size?, outline?, shadow?, sparkle?}`.
A material owns the fill color and lights the item: fill ramp, volume or bevel, outline stack
(light lip + warm dark ink taken from the material's own darkest shade, heavier on the shadow
side), specular, texture and contact shadow. Gold and silver are *satin*: broad warm faces,
a crisp lit edge bevel and a faint brushed grain. Every part of an object is its
own item with its own material, so a chest is wood planks + gold straps + gold lock + a gem,
each lit separately.

| material | use |
|---|---|
| gold, silver, pink_gold, bronze | polished metal parts: straps, rims, studs, crowns, frames |
| metal | banded metal in any `color` |
| gem | stones (`jewel`, `facet`, `diamond` shapes) |
| glass | bottles, orbs, windows: see-through middle (`fresnel`), dense rim. Put the contents on a layer **below** |
| liquid | potion contents: depth gradient, swirling wisps, glitter, bright meniscus — on a layer **below** a glass item, shaped as the bowl below a surface line that dips toward the viewer |
| energy | emissive light for streaks, beams and wisps: white-hot core, tight saturated halo, wide soft glow, glitter; no ink or shadow. On a clip layer with `blend: screen`, pick a saturated color so the screen lifts it to bright pink/cyan rather than white |
| crystal | magic crystal balls / orbs: deep body, spiral nebula, starfield, dark refraction rim, window highlight |
| jelly | candy, slime, gummy letters |
| velvet | cloth, cushions, capes, caps |
| wood, stone | chests, barrels, tablets, pedestals |
| pearl | pearls, porcelain, bubbles |
| enamel | colored inlays |

Typical sizes: the default feature size is about 7% of the item's smaller side. Pass `size`
for tiny parts (studs: 2) or when the default bevel looks too fat. Use `sparkle: false` on
minor parts so glints only land on the hero pieces.

**Light.** `set_light {sprite, angle, elevation?}` sets one key light for the whole sprite.
Every bevel, emboss, form light, metal, gem, rim light and cast shadow follows it
automatically, so a sprite never mixes light directions. Effects are authored for 120°
(top-left); `jewel`, `facet` and `coin` keep their baked top-left facet shading.

**Critique.** `critique_sprite {sprite}` renders full size and at 64 px (dark and light
backgrounds) and returns a 0-100 score built from weighted sub-scores (`parts`):

| weight | part | what it wants |
|---|---|---|
| 14 | values | wide value range, not everything midtone |
| 12 | speculars | 1–10 confident hot spots, on the side the sprite's light comes from |
| 10 | darks_outline | dark accents, and dark ink around (nearly) the whole silhouette |
| 12 | focal_point | contrast and hue contrast concentrated in one place (a gem, an emblem) |
| 12 | silhouette | not just a circle / rect / diamond / triangle / U: tapers, flares, clips, ornaments |
| 12 | read_64 | the edge separates from dark and from light backgrounds at 64 px |
| 10 | detail_64 | readable value shapes at 64 px that survive from full size |
| 10 | edges_canvas | crisp edges (no glow haze), 80–92% canvas use, no clipping |
| 8 | color | one hue family + accent, healthy saturation |

A collapsed fundamental (values, outline, 64 px read or detail) costs up to 10 extra points.
Flat clip-art scores ~50–70 and premium symbols ~80–92; 100 is rare. Each issue comes with a
fix that names the item / layer to change. Loop: `add_shapes` (with materials) →
`apply_style {target: sprite, finish: "premium"}` → `critique_sprite` → fix the named items →
`critique_sprite`, until ≥ 85 or only deliberate trade-offs remain (a coin *is* a circle).

Building a premium symbol without a recipe:
1. `add_sprite` 256×256; `set_light` (optional).
2. One layer per depth band (back → front). Block in each part with `rect` / `ellipse` / `svg`
   / `path` / `jewel` / `icon` and give it a material.
3. Small parts (studs, rivets, nails): tiny shapes with `{name: "silver", size: 2.5, sparkle: false, shadow: false}`.
4. Finish: `apply_style {target: sprite, finish: "premium" | "warm" | "magic"}`.
5. `critique_sprite`, fix what it reports, then repeat.

## Premium styles (`apply_style`)

One call puts an art-directed effect stack on a layer or item, tuned for polished slot /
casual-game art (see `docs/premium-style-notes.md` for the why):

| style | look |
|---|---|
| gold | slot gold: lemon → orange bands, cream specular, bright inner lip + dark-amber outline, sparkles, soft shadow |
| silver, pink_gold | the same build in silver / pink-lavender gold |
| metal | a banded metal generated from `color` (emerald bronze, violet chrome…) |
| gem | transparent stone in `color`: gemstone light, far-side kicker, top-left rim, deep outline, glow, glints — use on `jewel` |
| letter | title lettering: bright-to-deep face gradient, bevel, light/colored/dark outline stack, magenta 3D extrusion |
| candy | glossy pop look: domed bevel, gloss, warm orange outline band |
| magic | soft airbrushed volume, peach-light / blue-violet-shadow temperature shift, pink kicker, aura |
| enamel | colored enamel inlay set into metal |

`color` tints the style; `size` is the feature size in px (about 2.5% of the sprite: 6 at
256). `mode: "append"` adds to the existing stack. On a sprite, `finish: premium | warm | magic`
sets the post stack (bloom on hot highlights + sharpen + slight saturation).

## Recipes

`apply_recipe` builds a whole sprite from ordinary editable pieces:
bone, claw_slash, icon_tile, rune_stone, score_digits, chain, smoke_puff, potion,
flame_sword, slime, portal, impact, slot_symbol, jewel_cushion, and the premium set:
premium_gem (cut stone in a beaded bezel with prongs), premium_coin (rim + groove, recessed
field, relief emblem, dentils; `tilt` shows the edge), premium_crown (velvet cap, pearls,
per-item-lit jewels), premium_orb (glass crystal ball with nebula, refraction-dark edge,
specular + bounce light, on a gold claw stand), premium_letter (title text with outline stack
and extrusion).
Use them as a starting point, then `get_node` / `update_node` to art-direct.

## Workflow that works

1. `add_sprite` (e.g. 256×256 for an item icon, 512 for VFX).
2. Block in big shapes on a "base" layer; add details on layers above.
3. Give volume with layer effects: `bevel` + `drop_shadow`, or `glow` for VFX.
4. `render` after every few steps and look. Use `grid: true` to read exact coordinates and
   `highlight: [ids]` to see (and get) the bounds of specific items. Fix with `update_node`.
5. Animate: `make_frames` with `boil: true` and/or `tracks`, or draw frame by frame (below).
6. `export_png`, `export_animation` (GIF / APNG) or `export_atlas` (PNG + JSON for Phaser/PixiJS/Godot/Unity).
   `resize_sprite` scales a whole design for @2x or smaller targets.

## Frame-by-frame animation

An animation is every sprite named `<base>_NN` (`walk_01`, `walk_02`, …): the editor's
Timeline, `export_animation` and the atlas `animations` all group frames this way. Each frame
has a `hold` (how many timeline frames it stays on screen, default 1); the animation has an
`fps` (default 12) and a `loop` mode: `loop`, `ping_pong` (1 2 3 2 1 …) or `once`.

- `get_animations` — every animation with its frames (id, name, hold), fps and loop.
- `add_frame {animation, copy_of?, at?, count?, width?, height?}` — blank frame (one empty
  layer, sized like frame 1) or a copy of `copy_of`. Draw frame by frame by copying the
  previous frame and changing the pose (`update_node` on the copied items: their ids are new,
  `get_node` the new sprite to find them). `count: 3` chains copies. Frames renumber to stay in
  order. Start a new animation from an existing drawing: `add_frame {animation: "idle",
  copy_of: "<sprite id>"}`.
- `set_animation {animation, fps?, loop?, holds?: {id: n}, order?: [ids], move?: {from, to}}`
  — timing and order. Holds are the key to good timing: anticipation and impact frames held
  2–3, in-betweens 1 (animating "on twos" = every hold 2).
- `delete_frame {sprite}` — removes a frame and renumbers the rest.
- `export_animation {animation, path, scale?, background?, fps?, loop?}` — `.gif` (1-bit
  transparency: pass `background` for soft glows) or `.png` (APNG, full alpha). Holds,
  ping-pong and fps are respected.
- Review: `render_sheet {sprites: [frame ids]}` shows the frames side by side.

Good frame-by-frame practice: keep the canvas size equal across frames, the character's
feet/pivot at the same spot, and change only what moves; loops look best when the last frame
leads back into the first. In the editor the user sees an onion skin (previous frames red, next
frames green) and can pin any sprite as a faint light-table reference.

## Recipes for a great look

- Character / creature: smooth `path` body (wobble 1–2) → layer effects `cel_shade` +
  `rim_light` + `outline`; eyes and mouth on a layer above; soft shadow ellipse on a blurred,
  35% opacity layer below.
- Weapon / item icon: shapes on one layer with `bevel` + `outline`; wraps or engravings on a
  `clip` layer above; drop shadow.
- VFX: bright shapes with `glow` (two glows: tight + wide), white-hot detail cores, `sparks`;
  animate with `make_frames` tracks on radius / scale / opacity, `boil: true`.
- Painterly: draw in grays, then `gradient_map`; add `noise`, `texture` on strokes.
- Premium / slot / match-3 symbols (high detail): one layer per material.
  Face: `facet` with a radial gradient fill + `inner_glow` dark + `gloss`. Frame: `badge` on its
  own layer with `metal` (gold) + thin dark `outline` + `drop_shadow`. Emblem: `icon` or `svg` on
  a layer with `metal` or `bevel` + `outline` + offset `drop_shadow`. Finish with a `glint` (+glow).
  Ornament: `scroll` on its own `metal` layer under the frame (clasp) and rotated 180 on top (crest).
  Avoid heavy black outlines: they read as clip-art. Define edges with light (emboss, metal)
  and at most a 1 px dark contact line. Engrave emblems: dark fill + `inner_shadow` +
  `emboss {inset: true}`. Shadows of saturated colors should go deeper in hue, not gray.
  Objects: draw the silhouette as `svg`, put `metal` (profile dome for round objects) on its layer; jewels are small `facet`s with
  `gloss`. Detail comes from stacking layers with effects, not from one shape.

Color advice for game readability: a dark ink (not pure black) 2–4 px at 256 px,
a light top-left highlight, a cooler darker shadow, saturated accents only where the
eye should go.
