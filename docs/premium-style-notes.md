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

---

## Gap analysis, round 2: what still separates us from the references

We re-read the reference sheets (style only, same no-copy rule) and compared them with our
samples. The hand-tuned recipes had closed most of the gap. The remaining gaps were in the
**engine**: an agent drawing from primitives couldn't reach the same quality without a
recipe. The table lists each gap and where it now stands.

| gap | status |
|---|---|
| **Materials were effect soup.** Every recipe re-assembled metal + outline stack + sparkle + shadow by hand, so an agent had to know dozens of parameters to get "gold". | **Closed.** There are named `material`s on items (gold, silver, pink_gold, bronze, metal, gem, glass, jelly, velvet, wood, stone, pearl, enamel). Each bundles a ramp, volume, outline stack, specular, texture and shadow, and takes overrides (`color`, `size`, `outline`, `shadow`, `sparkle`). |
| **Inconsistent light.** Each effect had its own angle. Rotating the light meant editing every bevel, rim, specular and shadow, and agents mixed directions. | **Closed.** `Sprite.light` / MCP `set_light` re-aims every angle (layer, item, material and post effects) and swings every cast shadow to stay opposite the light. |
| **Glass was impossible.** A translucent fill just greyed out what was behind it. In the references, glass is clear in the middle and dense at the rim. | **Closed.** There is a `fresnel` effect and a `glass` material built on it. |
| **No self-evaluation.** Agents couldn't tell flat from premium without a human. | **Closed.** `critique_sprite` scores value range, highlights and darks, the 64 px read on dark and light backgrounds, small-size detail, glow haze, canvas use and clipping, and hue harmony. Each issue comes with a fix phrased in terms of the tools. |
| **Title lettering read poorly on dark reels.** A dark ink outline was the outermost ring. | **Closed.** The letter and candy styles now add a tight warm halo outside the ink. Candy uses the full letter build, so it has the same depth as the gold lettering. |
| **Sculpted bas-relief.** The reference coin carries a hand-sculpted animal in relief. We can only bevel an icon or SVG silhouette. | **Open.** It needs a height field painted with brush strokes, lit by `metal` / `emboss`. |
| **Organic painted masses** (clouds, capes, masks). The references stack many soft overlapping forms, each with its own light, warm and cool shifts, and lost edges. | **Partly closed.** Per-item materials (velvet, jelly) light each lump separately, but there is no "soft-edged lump" primitive and no automatic overlap occlusion. `paint_form` covers this by hand. |
| **Iridescent / holographic surfaces** (the rainbow texture sheet). | **Open.** `gradient_map` / `color_overlay` can approximate it, but there is no iridescent material whose hue follows the surface normal. |
| **Baked-light shapes.** `jewel`, `facet` and `coin` shade their facets for a top-left light, and `set_light` doesn't rotate them yet. | **Open.** Small. It needs the light passed into `geom::build`. |
| **Particle sheets** (glowing orbs with a cyan halo and a warm core, scattered by the hundred). | **Partly closed.** It works with `sparks` + two `glow`s + `sparkle`. There is no dedicated two-tone halo particle generator. |

Proof: a treasure chest, a potion and a horseshoe were each built purely from MCP primitive
calls plus `material` / `set_light` / `apply_style {finish}`, with no recipe code.

### Critique calibration (round 3)

The first critique gave 100 to almost everything. It is now a weighted sum of continuous
sub-scores with extra checks:
- value hierarchy;
- specular count and placement relative to the sprite's light;
- outline consistency (ink within a few px of the whole silhouette edge);
- focal point (luminance plus opponent-colour contrast, measured away from the outline);
- silhouette IoU against plain primitives;
- 64 px vs full-size detail.

A collapsed fundamental costs up to 10 extra points.

On the sample set:

| group | scores |
|---|---|
| deliberately bad / flat old samples | cloud demo 50, metal-effect coin 62, plain score digits 68 |
| premium recipes | 79–89 |
| primitive-built proofs | chest 79, horseshoe 90, potion 91 |

These scores sit flat ≥ 8 below premium, and a test pins that ordering.

The horseshoe was rebuilt with a computed silhouette:
- wide toe tapering to blunt calked heels, with a toe clip (silhouette IoU against a plain U fell from 0.82 to 0.61);
- a recessed fuller with nail holes;
- a chisel bevel on both edges.

Known blind spot: the critique can't judge *quality of rendering* inside a good structure. The
old painted cushion crown (blotchy brushwork, but a distinctive silhouette and a clear focal
point) still scores 96. Painterly noise vs. clean form needs a texture-coherence measure,
which is open.

---

## Round 4: the generated reference set (six symbols)

The user supplied four AI-generated sheets of six symbols: horseshoe, chest, potion, oval gem,
crown coin and crystal ball. We rebuilt each one through MCP calls only (primitives +
materials, no recipe code) and compared them side by side at 256 and 64 px. These are the
engine changes that closed most of the gap:

| what the references do | engine change |
|---|---|
| **Satin gold:** broad faces from deep orange-brown to lemon, chunky bevels, white speculars on the curvature, faint surface grain | `satin_gold` / `satin_silver` ramps. The gold and silver materials add a crisp chisel edge bevel and a 10% brushed texture on top of the smooth metal |
| **Warm brown ink**, heavier on the shadow side, with a thin light rim inside | `outline_stack {light, angle}`: the outer weight follows the key light (thin toward it, up to 1+light× on the far side) and `set_light` rotates it. Material inks mix the material's own deepest shade into a warm brown |
| **3/4 construction:** chest with a barrel-vault lid and a visible side; coin with a thick perspective edge | `box3` (front + receding side + flat or dome lid, plank seams, pre-shaded faces) and `cylinder` (top ellipse + body + reeding; rotate −90 for a coin) |
| **Potion liquid:** depth gradient, a swirling glowing streak, glitter, bright meniscus | `nebula` (spiral arms warped by noise, with a hot streak along each arm) and `glitter` effects. A `liquid` material: gradient + nebula + glitter + top rim light as the meniscus |
| **Crystal ball:** galaxy swirl, starfield, window highlight | A `crystal` material: deep form light + 2-arm nebula + glitter + dark refraction rim + gloss window |
| **Clear glass** over coloured contents | glass fresnel centre lowered to 0.08 with a stronger gloss window |

Still open after round 4:
- ~~The potion's swirl is a soft cloud.~~ Closed in round 5: a `streak` shape (a tapered S-swirl ribbon), a `core` effect (white-hot middle) and an `energy` material (core + saturated tight halo + wide glow + glitter, no ink or shadow). On a clip layer with screen blend above the liquid it gives the glowing ribbon. Lessons from tuning: in normal blend a saturated pink on pink liquid vanishes; in screen blend a light colour goes white. A saturated mid-pink in screen blend lands on the reference's luminous pink.
- The references show warm reflected light from the environment on the gold. We have no environment colour.
- Their gems have larger, brighter crown facets.

## Round 6: construction of the potion, coin, crystal ball and chest

The side-by-side still showed construction gaps: the potion was a sphere with a rectangle stuck
on top, the coin's crown was bars and a flat polygon, the crystal ball sat on a flat bar, and
the chest's wood was a single slab. The fixes went into new primitives, so any agent gets them
through MCP:

| what the references do | engine change |
|---|---|
| **A real flask:** a short wide neck that flows into a squashed bulb, a thick rolled rim, the cork seated inside the neck, a liquid surface seen as an ellipse with a bright meniscus, and a curved window reflection on the glass | `flask` shape with `part`: glass (bulb + neck joined by a polynomial smooth-max fillet), lip, liquid (inside the wall, filled to `level`, capped by the far half of the surface ellipse), surface, cork, shine. A potion is the same spec repeated per part on stacked layers |
| **Stamped crown:** pointed peaks joined by concave sweeps, ball tips, a separate band, all raised in relief | `crown` shape with body / band / tips parts, so each gets its own gold bevel and the global light |
| **Ornate stand:** a cup under the sphere, a stem, a round base and curled legs ending in balls | `cylinder.taper` (cups, stems, flared feet) and a `curl` shape (a tapered C or S ribbon with spiral volutes and ball knobs) |
| **Planked wood:** each plank a slightly different tone, dark gaps between planks with a light catch line under each, grain, and a dome that reads by banded shading | `box3` planks are now separate faces with tone jitter, dark gaps, catch lines and grain; the dome vault is drawn band by band, lighter toward the crest, with plank lines on the end cap |

Lessons from tuning:
- At 64 px a curved crown band reads as a smiling mouth. Keep `curve` near 0.03 on coins.
- The glass material's inner band is proportional to the material `size`. On a large flask, size 8 keeps the wall visible without turning the bulb lavender. The window reflection has to sit inside that band, otherwise the band hides it.
- A deeper liquid colour, with a dark `inner_glow` toward the edges, gives the depth of the reference.

## Round 7: coin face, barrel lid, bold gem, cup stand

| gap | change |
|---|---|
| The coin had a raised inner disc and a heavy bar | One face with a thin raised rim ring. The crown's body, band and tips each get a light-following `drop_shadow` so they stand in relief. The band is thinner, with a gentle curve |
| The chest lid read as a slab, and the straps were flat paths | `box3` with `part: bands` draws the straps from the box's own geometry. They run down the front and over the vault band by band, shaded lighter toward the crest, so they bend back with the lid. The vault is now drawn up to its real silhouette past the crest (`vault_reach`), and a deeper box (depth 64, lid 50) gives the ref's barrel read |
| The gem was busy at 64 px | `jewel.mains`: 6 mains give bigger facets, and below 8 mains the pavilion is drawn as big alternating light and dark triangles. The gem is now round, deep navy, contrast 1.4 |
| The orb's cup floated under the sphere | `cylinder.open`: no top face, and the top edge follows the front rim, so the sphere sits in the cup. The legs are C-curls with ball knobs at both ends |
| The glints were heavy | Material sparkle: one glint at 2.0×size (was two at 2.4×); the gem stone has 2 sparkles (was 3) |

Outline weight now matches the refs: about 1–1.5 px of warm dark ink at 256 px, heavier on the shadow side.

## Round 8: the crown coin

Before this round the coin had a raised inner disc and a heavy bar under the crown, and the
crown was flat and blocky. The references show a single face: a raised rim, a slightly
concave field, a crown stamped in relief, and a thick reeded edge.

| what the reference does | engine change |
|---|---|
| **Crown in relief:** bright bevel toward the light, warm dark bevel away from it, a tight dark side wall and a soft shadow into the field | `relief` effect: rounded height field lit by the key light (plus a specular streak), a wall cast a few px away from the light, and a blurred soft shadow beyond it. It is relit by `set_light`, like every other lit effect |
| **Crown shape:** triangular points with slightly concave flanks meeting in V valleys | `crown` flanks are now two shallow concave curves per valley instead of one U-sweep. The U turned the points into thin spikes |
| **Reeded edge** that reads at icon size | `cylinder` ridges draw a dark groove plus a light catch line per ridge |
| Optional beaded border | `beads` shape (a circle of round beads) |

The coin itself uses no new composite shape. It is a cylinder (face plus thick reeded edge),
then a field ellipse with a radial gold gradient (light upper-left falling to warm orange),
satin texture, and an inset emboss and inner shadow that make it concave. On top sit a rim
ring and the crown's body, band and tips, all gold with `relief`.

Lessons from tuning:
- The crown has to be a slightly different gold from the field (`gold` with a colour); otherwise the relief alone doesn't separate them.
- The bead ring spread the contrast around the edge, so the critique found no focal point (79 → 82 without it). The reference has no beads either, so they are left off.
