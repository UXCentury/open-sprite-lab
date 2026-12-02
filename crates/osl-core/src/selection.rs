//! Pixel selections (marquee, lasso, magic wand) and their outlines.
//!
//! A [`SelMask`] is a coverage grid over a sprite at a fixed supersampling `scale`, so
//! rectangles, ellipses and lassos combine exactly with add / subtract / intersect, and the
//! magic wand can grow from rendered pixels. [`SelMask::contours`] traces the selection back
//! into smooth sprite-space polygons (even-odd), which is what layer masks and clip paths store,
//! so everything built from a selection stays vector and resolution-independent.

use serde::{Deserialize, Serialize};

/// How a new shape combines with the existing selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelOp {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

impl SelOp {
    pub fn parse(s: &str) -> Option<SelOp> {
        Some(match s {
            "replace" | "new" => SelOp::Replace,
            "add" | "union" => SelOp::Add,
            "subtract" | "remove" => SelOp::Subtract,
            "intersect" => SelOp::Intersect,
            _ => return None,
        })
    }
}

/// Selection coverage over a sprite: `w × h` cells of `1 / scale` sprite pixels each.
#[derive(Clone, Debug, PartialEq)]
pub struct SelMask {
    pub w: usize,
    pub h: usize,
    /// Cells per sprite pixel.
    pub scale: f32,
    /// 0 = not selected, 255 = selected.
    pub a: Vec<u8>,
}

impl SelMask {
    /// Empty selection for a `sw × sh` sprite.
    pub fn new(sw: u32, sh: u32, scale: f32) -> SelMask {
        let (w, h) = (((sw as f32 * scale).round() as usize).max(1), ((sh as f32 * scale).round() as usize).max(1));
        SelMask { w, h, scale, a: vec![0; w * h] }
    }

    pub fn is_empty(&self) -> bool {
        self.a.iter().all(|&v| v < 128)
    }

    pub fn clear(&mut self) {
        self.a.fill(0);
    }

    pub fn select_all(&mut self) {
        self.a.fill(255);
    }

    pub fn invert(&mut self) {
        for v in &mut self.a {
            *v = 255 - *v;
        }
    }

    /// Is the sprite point `p` selected?
    pub fn contains(&self, p: [f32; 2]) -> bool {
        let (x, y) = ((p[0] * self.scale).floor(), (p[1] * self.scale).floor());
        x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h && self.a[y as usize * self.w + x as usize] >= 128
    }

    /// Selected area in sprite px², for tests and status lines.
    pub fn area(&self) -> f32 {
        self.a.iter().filter(|&&v| v >= 128).count() as f32 / (self.scale * self.scale)
    }

    /// Bounds of the selection in sprite px: `[x0, y0, x1, y1]`.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        for y in 0..self.h {
            for x in 0..self.w {
                if self.a[y * self.w + x] >= 128 {
                    x0 = x0.min(x);
                    y0 = y0.min(y);
                    x1 = x1.max(x + 1);
                    y1 = y1.max(y + 1);
                }
            }
        }
        (x0 != usize::MAX).then(|| [x0 as f32 / self.scale, y0 as f32 / self.scale, x1 as f32 / self.scale, y1 as f32 / self.scale])
    }

    /// Combine another mask of the same size into this one.
    pub fn combine(&mut self, other: &SelMask, op: SelOp) {
        debug_assert_eq!((self.w, self.h), (other.w, other.h));
        for (d, &s) in self.a.iter_mut().zip(&other.a) {
            *d = match op {
                SelOp::Replace => s,
                SelOp::Add => (*d).max(s),
                SelOp::Subtract => (*d).min(255 - s),
                SelOp::Intersect => (*d).min(s),
            };
        }
    }

    fn blank_like(&self) -> SelMask {
        SelMask { w: self.w, h: self.h, scale: self.scale, a: vec![0; self.a.len()] }
    }

    /// Combine an even-odd polygon region (sprite px) into the selection.
    pub fn polygon(&mut self, contours: &[Vec<[f32; 2]>], op: SelOp) {
        let mut m = self.blank_like();
        m.fill_even_odd(contours);
        self.combine(&m, op);
    }

    /// Combine an axis-aligned rectangle between two corners.
    pub fn rect(&mut self, a: [f32; 2], b: [f32; 2], op: SelOp) {
        let (x0, x1, y0, y1) = (a[0].min(b[0]), a[0].max(b[0]), a[1].min(b[1]), a[1].max(b[1]));
        self.polygon(&[vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]], op);
    }

    /// Combine the ellipse inscribed in the box between two corners.
    pub fn ellipse(&mut self, a: [f32; 2], b: [f32; 2], op: SelOp) {
        self.polygon(&[ellipse_polygon(a, b)], op);
    }

    /// Scanline even-odd fill, sampled at cell centres.
    fn fill_even_odd(&mut self, contours: &[Vec<[f32; 2]>]) {
        let s = self.scale;
        let mut xs: Vec<f32> = Vec::new();
        for row in 0..self.h {
            let y = (row as f32 + 0.5) / s;
            xs.clear();
            for c in contours.iter().filter(|c| c.len() >= 3) {
                for i in 0..c.len() {
                    let (p, q) = (c[i], c[(i + 1) % c.len()]);
                    if (p[1] <= y) != (q[1] <= y) {
                        let t = (y - p[1]) / (q[1] - p[1]);
                        xs.push(p[0] + t * (q[0] - p[0]));
                    }
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.chunks_exact(2) {
                // cells whose centre lies inside [x0, x1)
                let c0 = ((pair[0] * s - 0.5).ceil().max(0.0)) as usize;
                let c1 = ((pair[1] * s - 0.5).ceil().max(0.0) as usize).min(self.w);
                for cell in c0..c1 {
                    self.a[row * self.w + cell] = 255;
                }
            }
        }
    }

    /// Magic wand: select cells whose colour is within `tolerance` (0..1) of the colour at
    /// `seed` (sprite px). `rgba` is a premultiplied RGBA image of the sprite rendered at this
    /// mask's scale (`w × h`). `contiguous` = flood fill from the seed, else every matching cell.
    pub fn wand(&mut self, rgba: &[u8], seed: [f32; 2], tolerance: f32, contiguous: bool, op: SelOp) {
        if rgba.len() < self.w * self.h * 4 {
            return;
        }
        let (sx, sy) = ((seed[0] * self.scale).floor(), (seed[1] * self.scale).floor());
        if sx < 0.0 || sy < 0.0 || sx as usize >= self.w || sy as usize >= self.h {
            return;
        }
        let px = |i: usize| -> [f32; 4] {
            let c = &rgba[i * 4..i * 4 + 4];
            let a = c[3] as f32 / 255.0;
            // compare straight colour (and alpha), so soft edges of one colour still match
            let un = |v: u8| if a > 0.0 { (v as f32 / 255.0 / a).min(1.0) } else { 0.0 };
            [un(c[0]), un(c[1]), un(c[2]), a]
        };
        let target = px(sy as usize * self.w + sx as usize);
        let tol = tolerance.clamp(0.0, 1.0);
        let matches = |i: usize| -> bool {
            let c = px(i);
            if target[3] < 0.05 {
                // seeded on empty canvas: select (nearly) empty cells
                return c[3] <= tol.max(0.05);
            }
            let d = (c[0] - target[0]).abs().max((c[1] - target[1]).abs()).max((c[2] - target[2]).abs()).max((c[3] - target[3]).abs());
            d <= tol
        };
        let mut m = self.blank_like();
        if contiguous {
            let mut stack = vec![sy as usize * self.w + sx as usize];
            while let Some(i) = stack.pop() {
                if m.a[i] != 0 || !matches(i) {
                    continue;
                }
                m.a[i] = 255;
                let (x, y) = (i % self.w, i / self.w);
                if x > 0 {
                    stack.push(i - 1);
                }
                if x + 1 < self.w {
                    stack.push(i + 1);
                }
                if y > 0 {
                    stack.push(i - self.w);
                }
                if y + 1 < self.h {
                    stack.push(i + self.w);
                }
            }
        } else {
            for i in 0..m.a.len() {
                if matches(i) {
                    m.a[i] = 255;
                }
            }
        }
        self.combine(&m, op);
    }

    /// Grow (`px` > 0) or shrink (`px` < 0) the selection by about `px` sprite pixels.
    pub fn grow(&mut self, px: f32) {
        let r = (px.abs() * self.scale).round() as i64;
        if r == 0 {
            return;
        }
        let on = px > 0.0;
        let src = self.a.clone();
        let (w, h) = (self.w as i64, self.h as i64);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if (src[i] >= 128) == on {
                    continue;
                }
                'search: for dy in -r..=r {
                    for dx in -r..=r {
                        if dx * dx + dy * dy > r * r {
                            continue;
                        }
                        let (nx, ny) = (x + dx, y + dy);
                        // outside the sprite counts as unselected
                        let v = if nx < 0 || ny < 0 || nx >= w || ny >= h { false } else { src[(ny * w + nx) as usize] >= 128 };
                        if v == on {
                            self.a[i] = if on { 255 } else { 0 };
                            break 'search;
                        }
                    }
                }
            }
        }
    }

    /// Trace the selection outline into sprite-space polygons (even-odd: holes are separate
    /// loops), simplified and lightly smoothed so they look drawn, not stair-stepped.
    pub fn contours(&self) -> Vec<Vec<[f32; 2]>> {
        let (w, h) = (self.w as i64, self.h as i64);
        let on = |x: i64, y: i64| x >= 0 && y >= 0 && x < w && y < h && self.a[(y * w + x) as usize] >= 128;
        // directed boundary edges on cell corners, inside on the right (clockwise in y-down)
        let mut next: std::collections::HashMap<(i64, i64), Vec<(i64, i64)>> = std::collections::HashMap::new();
        for y in 0..h {
            for x in 0..w {
                if !on(x, y) {
                    continue;
                }
                if !on(x, y - 1) {
                    next.entry((x, y)).or_default().push((x + 1, y));
                }
                if !on(x + 1, y) {
                    next.entry((x + 1, y)).or_default().push((x + 1, y + 1));
                }
                if !on(x, y + 1) {
                    next.entry((x + 1, y + 1)).or_default().push((x, y + 1));
                }
                if !on(x - 1, y) {
                    next.entry((x, y + 1)).or_default().push((x, y));
                }
            }
        }
        let mut starts: Vec<(i64, i64)> = next.keys().copied().collect();
        starts.sort_unstable();
        let mut loops = vec![];
        for s in starts {
            while next.get(&s).is_some_and(|v| !v.is_empty()) {
                let mut lp = vec![s];
                let mut cur = s;
                while let Some(n) = next.get_mut(&cur).and_then(|v| v.pop()) {
                    if n == s {
                        break;
                    }
                    lp.push(n);
                    cur = n;
                }
                if lp.len() >= 4 {
                    loops.push(lp);
                }
            }
        }
        let inv = 1.0 / self.scale;
        loops
            .into_iter()
            .map(|lp| {
                let pts: Vec<[f32; 2]> = lp.iter().map(|&(x, y)| [x as f32 * inv, y as f32 * inv]).collect();
                // cut the cell-sized stair corners first, then simplify: diagonals come out
                // straight and real corners stay sharp
                simplify_closed(&chaikin_closed(&pts), 0.75 * inv)
            })
            .filter(|c| c.len() >= 3)
            .collect()
    }
}

/// Polygon approximating the ellipse inscribed in the box between two corners.
pub fn ellipse_polygon(a: [f32; 2], b: [f32; 2]) -> Vec<[f32; 2]> {
    let (cx, cy) = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
    let (rx, ry) = ((a[0] - b[0]).abs() / 2.0, (a[1] - b[1]).abs() / 2.0);
    let n = ((rx.max(ry) * 0.8) as usize).clamp(24, 256);
    (0..n)
        .map(|i| {
            let t = i as f32 / n as f32 * std::f32::consts::TAU;
            [cx + rx * t.cos(), cy + ry * t.sin()]
        })
        .collect()
}

/// Is `p` inside the even-odd region?
pub fn region_contains(contours: &[Vec<[f32; 2]>], p: [f32; 2]) -> bool {
    let mut inside = false;
    for c in contours.iter().filter(|c| c.len() >= 3) {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                inside = !inside;
            }
        }
    }
    inside
}

fn seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (qx * qx + qy * qy).sqrt()
}

fn rdp(pts: &[[f32; 2]], eps: f32, out: &mut Vec<[f32; 2]>) {
    if pts.len() < 3 {
        out.extend_from_slice(&pts[..pts.len().saturating_sub(1)]);
        return;
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let (mut best, mut at) = (0.0, 0);
    for (i, p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = seg_dist(*p, a, b);
        if d > best {
            best = d;
            at = i;
        }
    }
    if best > eps {
        rdp(&pts[..=at], eps, out);
        rdp(&pts[at..], eps, out);
    } else {
        out.push(a);
    }
}

/// Douglas–Peucker simplification of a closed polygon.
fn simplify_closed(pts: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    if pts.len() < 8 {
        return pts.to_vec();
    }
    // split at the point farthest from the first, simplify both halves
    let far = (1..pts.len())
        .max_by(|&i, &j| {
            let d = |k: usize| (pts[k][0] - pts[0][0]).powi(2) + (pts[k][1] - pts[0][1]).powi(2);
            d(i).total_cmp(&d(j))
        })
        .unwrap_or(pts.len() / 2);
    let mut out = vec![];
    rdp(&pts[..=far], eps, &mut out);
    let mut tail: Vec<[f32; 2]> = pts[far..].to_vec();
    tail.push(pts[0]);
    rdp(&tail, eps, &mut out);
    out
}

/// One round of Chaikin corner cutting (closed): softens the cell staircase.
fn chaikin_closed(pts: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let (p, q) = (pts[i], pts[(i + 1) % n]);
        out.push([p[0] * 0.75 + q[0] * 0.25, p[1] * 0.75 + q[1] * 0.25]);
        out.push([p[0] * 0.25 + q[0] * 0.75, p[1] * 0.25 + q[1] * 0.75]);
    }
    out
}
