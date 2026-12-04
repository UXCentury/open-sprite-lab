//! Background removal for imported and AI-generated images.
//!
//! Generators often return art on a flat colour, a soft gradient, or a fake "transparency"
//! checkerboard baked into the pixels. [`clean_background`] finds that background from the
//! image border, removes it with soft anti-aliased edges, takes the background colour back out
//! of the edge pixels (no light or dark halo), drops leftover specks, and can crop to the art.

use tiny_skia::Pixmap;

/// Which background pixels go.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanMode {
    /// Only background connected to the image border (keeps matching colours inside the art,
    /// e.g. white highlights on a white background).
    Edges,
    /// Every pixel near a background colour, including holes enclosed by the art.
    Everywhere,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CleanOptions {
    /// Colour distance (0..1) at or under which a pixel counts as background.
    pub tolerance: f32,
    /// Extra distance over which edge pixels fade from clear to opaque.
    pub softness: f32,
    pub mode: CleanMode,
    /// Let the fill follow slow background gradients and vignettes.
    pub gradients: bool,
    /// Remove opaque islands smaller than this many pixels (0: keep all; negative: automatic).
    pub min_island: i64,
    /// Crop to the art (plus `padding`).
    pub trim: bool,
    pub padding: u32,
    /// Clean even when the border is already transparent.
    pub force: bool,
}

impl Default for CleanOptions {
    fn default() -> Self {
        CleanOptions { tolerance: 0.1, softness: 0.08, mode: CleanMode::Edges, gradients: true, min_island: -1, trim: true, padding: 2, force: false }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct CleanReport {
    /// Background colours found (hex); two for a checkerboard.
    pub background: Vec<String>,
    /// Share of the pixels made transparent.
    pub removed: f32,
    /// Crop applied: x, y, width, height in the original image.
    pub crop: [u32; 4],
    /// The border was already transparent: nothing done.
    pub already_clean: bool,
    pub specks_removed: usize,
}

type Rgb = [f32; 3];

/// Perceptual-ish RGB distance ("redmean"), 0..1.
fn dist(a: Rgb, b: Rgb) -> f32 {
    let r = (a[0] + b[0]) * 0.5;
    let (dr, dg, db) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (((2.0 + r) * dr * dr + 4.0 * dg * dg + (3.0 - r) * db * db) / 9.0).sqrt()
}

fn hex(c: Rgb) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

/// Straight (not premultiplied) RGBA in 0..1.
fn unpack(pm: &Pixmap) -> Vec<[f32; 4]> {
    pm.pixels()
        .iter()
        .map(|p| {
            let c = p.demultiply();
            [c.red() as f32 / 255.0, c.green() as f32 / 255.0, c.blue() as f32 / 255.0, c.alpha() as f32 / 255.0]
        })
        .collect()
}

fn pack(px: &[[f32; 4]], w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).expect("size");
    for (d, s) in pm.pixels_mut().iter_mut().zip(px) {
        let a = s[3].clamp(0.0, 1.0);
        let q = |v: f32| (v.clamp(0.0, 1.0) * a * 255.0).round() as u8;
        *d = tiny_skia::PremultipliedColorU8::from_rgba(q(s[0]), q(s[1]), q(s[2]), (a * 255.0).round() as u8).unwrap();
    }
    pm
}

/// The background colours, from the opaque border pixels: the main colour, plus a second one
/// when the border alternates between two (a baked-in checkerboard).
fn border_colours(px: &[[f32; 4]], w: usize, h: usize) -> (Vec<Rgb>, f32) {
    let mut border = vec![];
    let mut clear = 0usize;
    let mut take = |i: usize| {
        let p = px[i];
        if p[3] < 0.5 {
            clear += 1;
        } else {
            border.push([p[0], p[1], p[2]]);
        }
    };
    for x in 0..w {
        take(x);
        take((h - 1) * w + x);
    }
    for y in 1..h.saturating_sub(1) {
        take(y * w);
        take(y * w + w - 1);
    }
    let total = (border.len() + clear).max(1);
    let clear_share = clear as f32 / total as f32;
    // most common colour bin (5 bits per channel), then the mean of the pixels close to it
    let top = |pts: &[Rgb]| -> Option<(Rgb, usize)> {
        let mut bins = std::collections::HashMap::<u32, usize>::new();
        for p in pts {
            let k = p.iter().fold(0u32, |k, v| (k << 5) | ((v * 31.0).round() as u32));
            *bins.entry(k).or_default() += 1;
        }
        let (k, _) = bins.into_iter().max_by_key(|e| e.1)?;
        let c = [((k >> 10) & 31) as f32 / 31.0, ((k >> 5) & 31) as f32 / 31.0, (k & 31) as f32 / 31.0];
        let near: Vec<&Rgb> = pts.iter().filter(|p| dist(**p, c) < 0.06).collect();
        let n = near.len().max(1) as f32;
        let mean = near.iter().fold([0.0; 3], |m, p| [m[0] + p[0] / n, m[1] + p[1] / n, m[2] + p[2] / n]);
        Some((mean, near.len()))
    };
    let mut out = vec![];
    if let Some((a, _)) = top(&border) {
        out.push(a);
        let rest: Vec<Rgb> = border.iter().copied().filter(|p| dist(*p, a) >= 0.06).collect();
        if let Some((b, n)) = top(&rest) {
            if n as f32 > border.len() as f32 * 0.15 {
                out.push(b);
            }
        }
    }
    (out, clear_share)
}

/// Remove the background of `img`. Returns the cleaned image and what was done.
pub fn clean_background(img: &Pixmap, o: &CleanOptions) -> Result<(Pixmap, CleanReport), String> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w < 3 || h < 3 {
        return Err("image too small to clean".into());
    }
    let mut px = unpack(img);
    let (bg, clear_share) = border_colours(&px, w, h);
    if (clear_share > 0.6 && !o.force) || bg.is_empty() {
        let report = CleanReport { background: vec![], removed: 0.0, crop: [0, 0, w as u32, h as u32], already_clean: true, specks_removed: 0 };
        return Ok((img.clone(), report));
    }
    let tol = o.tolerance.clamp(0.0, 1.0);
    let soft = o.softness.max(0.001);
    // distance to the nearest background colour, and which one
    let (d, nearest): (Vec<f32>, Vec<usize>) = px
        .iter()
        .map(|p| bg.iter().enumerate().map(|(k, b)| (dist([p[0], p[1], p[2]], *b), k)).fold((f32::MAX, 0), |m, e| if e.0 < m.0 { e } else { m }))
        .unzip();
    fn px_rgb(px: &[[f32; 4]], i: usize) -> Rgb {
        [px[i][0], px[i][1], px[i][2]]
    }

    // the background region
    let mut region = vec![false; w * h];
    match o.mode {
        CleanMode::Everywhere => {
            for i in 0..w * h {
                region[i] = d[i] <= tol || px[i][3] < 0.02;
            }
        }
        CleanMode::Edges => {
            let mut stack = vec![];
            let seed = |i: usize, region: &mut Vec<bool>, stack: &mut Vec<usize>| {
                if !region[i] && (d[i] <= tol || px[i][3] < 0.02) {
                    region[i] = true;
                    stack.push(i);
                }
            };
            for x in 0..w {
                seed(x, &mut region, &mut stack);
                seed((h - 1) * w + x, &mut region, &mut stack);
            }
            for y in 0..h {
                seed(y * w, &mut region, &mut stack);
                seed(y * w + w - 1, &mut region, &mut stack);
            }
            // gradients: step to a neighbour that is close to this pixel and not far from the
            // background, so a slow vignette is followed but the art's edge stops the fill
            let step = tol * 0.35;
            let reach = tol * 2.5;
            while let Some(i) = stack.pop() {
                let (x, y) = (i % w, i / w);
                let here = px_rgb(&px, i);
                let mut visit = |j: usize| {
                    if region[j] {
                        return;
                    }
                    let ok = d[j] <= tol || px[j][3] < 0.02 || (o.gradients && d[j] <= reach && dist(px_rgb(&px, j), here) <= step);
                    if ok {
                        region[j] = true;
                        stack.push(j);
                    }
                };
                if x > 0 {
                    visit(i - 1);
                }
                if x + 1 < w {
                    visit(i + 1);
                }
                if y > 0 {
                    visit(i - w);
                }
                if y + 1 < h {
                    visit(i + w);
                }
            }
        }
    }

    // alpha: the region goes clear. The art's rim (within 2 px of it) is un-mixed: each rim
    // pixel is taken as a blend of the background and the art colour next to it (the mean of
    // nearby solid pixels), which gives its coverage; then the background is taken back out of
    // its colour, so anti-aliased edges keep their softness without a halo.
    let mut removed = 0usize;
    let mut alpha: Vec<f32> = px.iter().map(|p| p[3]).collect();
    for i in 0..w * h {
        if region[i] {
            alpha[i] = 0.0;
            removed += 1;
        }
    }
    let within = |x: usize, y: usize, r: i64, f: &dyn Fn(usize) -> bool| -> bool {
        for dy in -r..=r {
            for dx in -r..=r {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && f(ny as usize * w + nx as usize) {
                    return true;
                }
            }
        }
        false
    };
    let rim: Vec<bool> = (0..w * h).map(|i| !region[i] && within(i % w, i / w, 2, &|j| region[j])).collect();
    let src = px.clone();
    for i in 0..w * h {
        if !rim[i] {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let b = bg[nearest[i]];
        let c = px_rgb(&src, i);
        // the art colour beside this pixel
        let (mut f, mut n) = ([0.0f32; 3], 0.0f32);
        for dy in -3i64..=3 {
            for dx in -3i64..=3 {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if !region[j] && !rim[j] {
                    let q = px_rgb(&src, j);
                    f = [f[0] + q[0], f[1] + q[1], f[2] + q[2]];
                    n += 1.0;
                }
            }
        }
        let ramp = {
            let t = ((d[i] - tol) / soft).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let fb = if n > 0.0 { [f[0] / n - b[0], f[1] / n - b[1], f[2] / n - b[2]] } else { [0.0; 3] };
        let len2 = fb[0] * fb[0] + fb[1] * fb[1] + fb[2] * fb[2];
        let a = if d[i] <= tol {
            0.0
        } else if len2 > 0.15 * 0.15 {
            let cb = [c[0] - b[0], c[1] - b[1], c[2] - b[2]];
            ((cb[0] * fb[0] + cb[1] * fb[1] + cb[2] * fb[2]) / len2).clamp(0.0, 1.0)
        } else {
            ramp
        };
        if a < 0.999 {
            let p = &mut px[i];
            if a > 0.01 {
                for k in 0..3 {
                    p[k] = ((p[k] - (1.0 - a) * b[k]) / a).clamp(0.0, 1.0);
                }
            }
            alpha[i] = alpha[i].min(a);
        }
    }

    // specks: opaque islands too small to be art
    let min_island = if o.min_island < 0 { ((w * h) as f32 * 0.0004).max(12.0) as usize } else { o.min_island as usize };
    let mut specks = 0;
    if min_island > 0 {
        let mut seen = vec![false; w * h];
        for start in 0..w * h {
            if seen[start] || alpha[start] < 0.5 {
                continue;
            }
            let mut comp = vec![start];
            seen[start] = true;
            let mut k = 0;
            while k < comp.len() {
                let i = comp[k];
                k += 1;
                let (x, y) = ((i % w) as i64, (i / w) as i64);
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if !seen[j] && alpha[j] >= 0.5 {
                        seen[j] = true;
                        comp.push(j);
                    }
                }
            }
            if comp.len() < min_island {
                specks += 1;
                for i in comp {
                    alpha[i] = 0.0;
                }
            }
        }
        // faint pixels left around removed specks
        for i in 0..w * h {
            if alpha[i] < 0.5 && alpha[i] > 0.0 {
                let (x, y) = (i % w, i / w);
                let near_art = (y.saturating_sub(1)..=(y + 1).min(h - 1)).any(|ny| (x.saturating_sub(1)..=(x + 1).min(w - 1)).any(|nx| alpha[ny * w + nx] >= 0.5));
                if !near_art {
                    alpha[i] = 0.0;
                }
            }
        }
    }
    for (p, a) in px.iter_mut().zip(&alpha) {
        p[3] = *a;
    }

    // crop to the art
    let mut crop = [0u32, 0, w as u32, h as u32];
    let mut out = pack(&px, w as u32, h as u32);
    if o.trim {
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for y in 0..h {
            for x in 0..w {
                if alpha[y * w + x] > 0.02 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x);
                    y1 = y1.max(y);
                }
            }
        }
        if x1 >= x0 && y1 >= y0 {
            let p = o.padding as usize;
            let (x0, y0) = (x0.saturating_sub(p), y0.saturating_sub(p));
            let (x1, y1) = ((x1 + p).min(w - 1), (y1 + p).min(h - 1));
            let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
            if (cw, ch) != (w, h) {
                let mut c = Pixmap::new(cw as u32, ch as u32).expect("size");
                for y in 0..ch {
                    let src = &out.pixels()[(y0 + y) * w + x0..(y0 + y) * w + x0 + cw];
                    c.pixels_mut()[y * cw..(y + 1) * cw].copy_from_slice(src);
                }
                out = c;
                crop = [x0 as u32, y0 as u32, cw as u32, ch as u32];
            }
        }
    }
    let report = CleanReport { background: bg.iter().map(|c| hex(*c)).collect(), removed: removed as f32 / (w * h) as f32, crop, already_clean: false, specks_removed: specks };
    Ok((out, report))
}

/// Clean a PNG file into `<stem>.clean.png` next to it; returns the new path and the report.
pub fn clean_file(path: &std::path::Path, o: &CleanOptions) -> Result<(std::path::PathBuf, CleanReport), String> {
    let img = Pixmap::load_png(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (out, report) = clean_background(&img, o)?;
    if report.already_clean {
        return Ok((path.to_path_buf(), report));
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("image".into());
    let stem = stem.trim_end_matches(".clean");
    let dest = path.with_file_name(format!("{stem}.clean.png"));
    out.save_png(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok((dest, report))
}

impl crate::model::Project {
    /// Remove the background of an image item: the cleaned picture is written next to its
    /// file (`<stem>.clean.png`) and the item switches to it, keeping the art where it was
    /// (a crop shrinks the item around the art). The original file is left as it was.
    pub fn clean_image_item(&mut self, item: &str, o: &CleanOptions) -> Result<CleanReport, String> {
        let it = self.item_mut(item)?;
        let crate::model::Shape::Image { path, w, h } = &mut it.shape else { return Err(format!("'{item}' is not an image")) };
        let src = Pixmap::load_png(path.as_str()).map_err(|e| format!("{path}: {e}"))?;
        let (dest, report) = clean_file(std::path::Path::new(path.as_str()), o)?;
        if report.already_clean {
            return Ok(report);
        }
        let (sx, sy) = (*w / src.width() as f32, *h / src.height() as f32);
        let [cx, cy, cw, ch] = report.crop;
        // the crop's centre, in the item's own coordinates (origin at the picture's centre)
        let local = [(cx as f32 + cw as f32 / 2.0 - src.width() as f32 / 2.0) * sx, (cy as f32 + ch as f32 / 2.0 - src.height() as f32 / 2.0) * sy];
        *path = dest.to_string_lossy().to_string();
        *w = cw as f32 * sx;
        *h = ch as f32 * sy;
        let at = it.transform.apply(local);
        it.transform.x = at[0];
        it.transform.y = at[1];
        crate::render::clear_image_cache();
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Pixmap {
        let mut pm = Pixmap::new(w, h).unwrap();
        for y in 0..h {
            for x in 0..w {
                let [r, g, b, a] = f(x, y);
                pm.pixels_mut()[(y * w + x) as usize] = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
            }
        }
        pm
    }

    fn alpha(pm: &Pixmap, x: u32, y: u32) -> u8 {
        pm.pixel(x, y).unwrap().alpha()
    }

    fn disc(x: u32, y: u32, cx: f32, cy: f32, r: f32) -> bool {
        let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
        dx * dx + dy * dy <= r * r
    }

    #[test]
    fn white_background_goes_and_white_highlight_inside_stays() {
        // red disc with a white highlight, on white
        let img = canvas(64, 64, |x, y| {
            if disc(x, y, 28.0, 28.0, 3.0) {
                [255, 255, 255, 255]
            } else if disc(x, y, 32.0, 32.0, 20.0) {
                [200, 30, 30, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        let o = CleanOptions { trim: false, ..Default::default() };
        let (out, r) = clean_background(&img, &o).unwrap();
        assert_eq!(r.background, ["#ffffff"]);
        assert_eq!(alpha(&out, 2, 2), 0);
        assert_eq!(alpha(&out, 32, 45), 255);
        assert_eq!(alpha(&out, 28, 28), 255, "highlight inside the art is kept in Edges mode");
        // Everywhere also takes the highlight
        let (out, _) = clean_background(&img, &CleanOptions { mode: CleanMode::Everywhere, ..o }).unwrap();
        assert_eq!(alpha(&out, 28, 28), 0);
    }

    #[test]
    fn checkerboard_and_specks_are_removed_and_the_art_is_cropped() {
        // a fake transparency checkerboard with a blue square and one stray dot
        let img = canvas(80, 60, |x, y| {
            if (20..50).contains(&x) && (15..40).contains(&y) {
                [30, 60, 200, 255]
            } else if (70..72).contains(&x) && (50..52).contains(&y) {
                [10, 10, 10, 255]
            } else if ((x / 8) + (y / 8)) % 2 == 0 {
                [255, 255, 255, 255]
            } else {
                [204, 204, 204, 255]
            }
        });
        let (out, r) = clean_background(&img, &CleanOptions::default()).unwrap();
        assert_eq!(r.background.len(), 2, "{:?}", r.background);
        assert_eq!(r.specks_removed, 1);
        assert_eq!(r.crop, [18, 13, 34, 29]);
        assert_eq!((out.width(), out.height()), (34, 29));
        assert_eq!(alpha(&out, 0, 0), 0);
        assert_eq!(alpha(&out, 17, 14), 255);
    }

    #[test]
    fn gradient_background_is_followed() {
        // vertical grey gradient, too wide for the plain tolerance, with a dark circle
        let img = canvas(64, 64, |x, y| {
            if disc(x, y, 32.0, 32.0, 14.0) {
                [20, 20, 20, 255]
            } else {
                let v = 250 - (y * 90 / 63) as u8;
                [v, v, v, 255]
            }
        });
        let (out, _) = clean_background(&img, &CleanOptions { trim: false, ..Default::default() }).unwrap();
        assert_eq!(alpha(&out, 1, 62), 0, "the darker bottom of the gradient goes too");
        assert_eq!(alpha(&out, 32, 32), 255);
    }

    #[test]
    fn edges_lose_the_background_tint() {
        // a black disc on white, anti-aliased: the rim pixels are grey
        let img = canvas(48, 48, |x, y| {
            let (dx, dy) = (x as f32 + 0.5 - 24.0, y as f32 + 0.5 - 24.0);
            let cov = (14.0 - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let v = (255.0 * (1.0 - cov)) as u8;
            [v, v, v, 255]
        });
        let (out, _) = clean_background(&img, &CleanOptions { trim: false, ..Default::default() }).unwrap();
        for p in out.pixels() {
            let c = p.demultiply();
            if c.alpha() > 20 {
                assert!(c.red() < 60, "rim pixel stays dark once the white is taken out: {c:?}");
            }
        }
    }

    #[test]
    fn already_transparent_images_are_left_alone() {
        let img = canvas(32, 32, |x, y| if disc(x, y, 16.0, 16.0, 8.0) { [0, 200, 0, 255] } else { [0, 0, 0, 0] });
        let (_, r) = clean_background(&img, &CleanOptions::default()).unwrap();
        assert!(r.already_clean);
    }

    #[test]
    fn cleaning_an_image_item_keeps_the_art_in_place() {
        let dir = std::env::temp_dir().join(format!("osl_clean_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("art.png");
        // 100x50 white picture with a red block at x 60..80, y 10..30
        canvas(100, 50, |x, y| if (60..80).contains(&x) && (10..30).contains(&y) { [220, 0, 0, 255] } else { [255, 255, 255, 255] }).save_png(&file).unwrap();
        let mut p = crate::model::Project::new("t");
        let sid = p.add_sprite("s", 400, 400);
        let lid = p.add_layer(&sid, "l").unwrap();
        // shown at twice its size, centred at (200, 200)
        let id = p.add_item(&lid, "img", crate::model::Shape::Image { path: file.to_string_lossy().to_string(), w: 200.0, h: 100.0 }, None, crate::model::Transform::at(200.0, 200.0)).unwrap();
        let before = crate::render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
        let r = p.clean_image_item(&id, &CleanOptions { padding: 0, ..Default::default() }).unwrap();
        assert_eq!(r.crop, [60, 10, 20, 20]);
        let it = p.item(&id).unwrap();
        let crate::model::Shape::Image { path, w, h } = &it.shape else { panic!() };
        assert!(path.ends_with("art.clean.png"));
        assert_eq!((*w, *h), (40.0, 40.0));
        // red block spanned x 220..260, y 170..210 on the sprite
        assert_eq!((it.transform.x, it.transform.y), (240.0, 190.0));
        let after = crate::render::render_sprite(p.sprite(&sid).unwrap(), 1.0);
        assert_eq!(before.pixel(240, 190).unwrap().red(), after.pixel(240, 190).unwrap().red());
        assert_eq!(after.pixel(150, 200).unwrap().alpha(), 0, "the white is gone");
        std::fs::remove_dir_all(&dir).ok();
    }
}
