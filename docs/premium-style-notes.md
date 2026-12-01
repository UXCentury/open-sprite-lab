# Premium slot-art style: technique notes

These notes come from studying three reference sprite sheets of polished slot and casual-game
symbols: a gold coin and plaque set, a purple fantasy set and a candy/VFX set. We studied the
**technique only**. No reference pixels, tracings or colour samples were copied into this repo,
and every palette below is described in words or rebuilt from our own ramps. The goal is to
explain *why* that art reads as "S-grade" and how OpenSpriteLab reproduces each trick
procedurally.

---

## 1. Gems: facets, specular highlights and internal refraction

The jewels in the references (a blue stone set in a gold bracer, a violet lens in a pink-gold
crown piece) are not glossy blobs. They read as cut stones because:

- **The outline is a real cut.** It is oval, marquise or lens-shaped, with a thin bright
  girdle lip just inside the silhouette.
- **The crown facets form a radial pattern.** Kites and star facets fan out from a flat table.
  Neighbouring facets alternate light and dark, so every plane reads separately. A smooth
  gradient would read as plastic.
- **Light is inverted compared with an opaque object.** Facets near the light are bright and
  get white cut-lines. The far side (bottom-right) is *also* luminous, because light that
  enters the stone comes back out there. The darkest values are the deep pavilion
  reflections in the middle and the outer facets that sit sideways to the light.
- **The pavilion shows through the table.** Through the flat top you see the back facets
  mirrored: dark "arrows" running toward the main facets, lighter wedges between them, and on
  elongated cuts a dark "bow-tie" across the short axis. This internal refraction is the
  single biggest cue that the stone is transparent.
- **Specular highlights are tiny and confident.** There is a soft white window reflection on
  the lit half of the table, one or two 4/8-ray star glints, and a few facets that flash pure
  spectral colour (fire).

**In OpenSpriteLab:** the `jewel` shape has eight cuts and builds the full facet map: table,
star, kite and upper-girdle facets, pavilion arrows, bow-tie, girdle band, window reflection,
fire facets and bright/dark cut lines. All of it is shaded from the fill colour. The `gem`
style puts the light-through-stone work on top: `gemstone`, a far-side kicker `rim_light`, a
top-left rim, a deep `outline_stack`, `glow` and `sparkle`.

## 2. Gold: banding and multi-step bevel ramps

The coins and plaque frames are the clearest lesson.

- **The palette climbs to lemon, not white.** Shadows are red-orange and brown-orange, the
  body is saturated orange-yellow, the lights are lemon yellow and only the specular approaches
  cream-white. Gold never goes grey or olive.
- **Reflections are banded.** A polished surface mirrors its surroundings, so the value
  doesn't climb steadily. It alternates bright crest, darker trough, brighter crest along the
  bevel, with a darker "horizon" band across flat areas. This non-monotonic ramp is what says
  "metal" rather than "yellow plastic".
- **Bevels are multi-step.** A coin has a raised outer rim with a groove inside it, then a
  recessed field, then a raised emblem in relief. Each step catches light on its top-left lip
  and darkens on its bottom-right lip, so the edge reads as a stack of tiny lit planes.
- **Thickness sells the object.** On the tilted coins the edge band is visible, darker and
  reeded.

**In OpenSpriteLab:**
- The `metal` effect has a new `slot_gold` preset (lemon to orange-red) and a `pink_gold`
  preset.
- `metal {color, bands}` generates a banded ramp from any hue (`effects::banded_ramp`). Troughs
  drift toward red-violet and crests toward warm yellow, the way a painter shifts value.
- The `ridge` profile gives the rim-plus-groove step. `premium_coin` stacks rim → recessed
  field (with `inner_shadow`) → dentil beads → relief emblem, and adds an edge band when
  `tilt` > 0.

## 3. Rim light, the outline stack and glow/bloom

- **Outlines are stacked, never a single black line.** The title lettering shows the pattern
  most clearly. From the inside out:
  1. a thin light lip just inside the edge;
  2. the face;
  3. a saturated band in a deeper, hotter hue (orange around yellow), often a vertical
     gradient;
  4. a thin dark ink in a deep hue of the same family (dark red, never black);
  5. a solid 3D extrusion in a *contrasting* hue (magenta or maroon under gold).

  The candy lettering uses the same idea with a warm orange band around pink.
- **Rim and kicker light.** The fantasy pieces get a soft coloured back light on the shadow
  side: pink on violet clouds and capes. It separates the form from a dark background without
  an outline. Lit edges get a crisp bright rim.
- **Glow and bloom only on the hottest pixels.** The orb and particles have an aura. On metal,
  the highlights bloom a little beyond the edge. Bloom is tinted (warm on gold, violet on
  magic), not neutral white.

**In OpenSpriteLab:**
- `outline_stack {rings:[{color, width, inner?, bottom?}]}` draws the whole stack in one pass
  from shared distance fields.
- `extrude {dx, dy, color, far}` adds block depth.
- `rim_light` gains `softness` and `strength`, so it can act as a soft kicker.
- `bloom` gains `tint`.
- `sparkle` places star glints on the hottest highlights.
- `color_overlay {fit: true}` makes the face gradient layout-independent, which the `letter`
  and `candy` styles rely on.

## 4. Painterly texture

The purple set is visibly *painted*: airbrushed volumes, soft lost edges inside the form, and
low-frequency mottling where the colour wanders slightly. There are no mechanical gradients.
The metal and gems are also not perfectly clean. Facets "flash" unevenly, and gold has a faint
grain.

**In OpenSpriteLab:**
- The `magic` style uses `form_light` for the airbrushed volume.
- A `fit` radial soft-light overlay adds a temperature shift (peach light, blue-violet shadow),
  then low-frequency `noise` adds mottling.
- Jewels randomise facet values per seed.
- For hand-painted work the existing `paint_form` / `paint` brush engine still applies on top.

## 5. Colour palette relationships

These are described as relationships, not sampled values:

- **Shadows shift hue and gain saturation.**
  - Gold shadows lean red-orange.
  - Violet shadows lean blue-violet.
  - Pink shadows lean magenta-maroon.

  Shadows never mix toward grey. (`Color::deepen` already does this.)
- **Lights shift warm and lose a little saturation.** Gold lights go lemon, violet lights go
  peach-lavender, and the specular is a near-white tinted with the light.
- **Complementary accents create pop.**
  - A magenta extrusion under gold.
  - A blue stone set in gold.
  - A warm orange outline around hot pink.
  - A cyan glow around warm particle cores.
- **Value structure:** the darkest darks are confined to thin inks and gem interiors, while
  big areas stay mid-to-light. This keeps symbols bright on a dark reel.

## 6. The read at small sizes

Slot symbols are shown at around 64–128 px, so the art is designed to survive that:

- **The silhouette carries it.** A dark ink ring plus a light outer band gives a strong edge
  on any background.
- **Contrast is hierarchical.** At 64 px the facet detail merges into a luminous centre with a
  dark rim, and the gold banding merges into a "bright top-left / deeper bottom-right"
  gradient. Both still read.
- **Highlights are few and big.** One or two star glints survive down-scaling. Hundreds of
  tiny ones turn into noise.
- **Thin detail is optional.** Dentils, beads and cut-lines are bonuses at full size and
  harmless when they blur.

OpenSpriteLab's renders are 2× supersampled. Every new effect has its sizes in sprite pixels,
so `resize_sprite` scales the whole design, including `outline_stack` ring widths, `extrude`
depth and per-item effects.

---

## Technique → feature map

| technique | where |
|---|---|
| cut-stone facet map, pavilion refraction, fire | `Shape::Jewel` (`geom::jewel`, 8 cuts) |
| light through the stone, far-side kicker | `gem` style (`gemstone` + soft `rim_light`) |
| banded gold / any-hue metal | `metal` `slot_gold`, `pink_gold`, `color` + `bands` (`effects::banded_ramp`) |
| multi-step bevels | `metal` / `emboss` `ridge` profile, layered rim → field → relief in `premium_coin` |
| outline stack | `outline_stack` effect |
| block depth | `extrude` effect |
| kicker / soft rim | `rim_light` `softness`, `strength` |
| tinted bloom, star glints | `bloom` `tint`, `sparkle` effect |
| layout-independent face gradients | `color_overlay` `fit` |
| per-object lighting (jewels on a band) | `Item.effects` (per-item effect stacks) |
| one-call looks | `styles::style_effects` / `finish_effects` → MCP `apply_style`, editor "✨ style" and "finish" |
| glass sphere: inner nebula, refraction-dark edge, specular + bounce light | recipe `premium_orb` (clip layers in screen / multiply / add) |
| complete symbols | recipes `premium_gem`, `premium_coin`, `premium_crown`, `premium_orb`, `premium_letter` |
