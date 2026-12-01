//! SVG path data (`d` attribute) → flattened contours, plus a built-in icon library.
//! Supports M L H V C S Q T A Z in absolute and relative form.

use crate::geom::P;
use std::f32::consts::{PI, TAU};

pub struct Contour {
    pub pts: Vec<P>,
    pub closed: bool,
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Lexer<'a> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    fn peek_cmd(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.s.get(self.i)?;
        c.is_ascii_alphabetic().then_some(c)
    }
    fn at_number(&mut self) -> bool {
        self.skip();
        matches!(self.s.get(self.i), Some(c) if c.is_ascii_digit() || *c == b'-' || *c == b'+' || *c == b'.')
    }
    fn num(&mut self) -> Result<f32, String> {
        self.skip();
        let start = self.i;
        let s = self.s;
        if matches!(s.get(self.i), Some(b'-') | Some(b'+')) {
            self.i += 1;
        }
        let mut dot = false;
        while let Some(&c) = s.get(self.i) {
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                self.i += 1;
            } else {
                break;
            }
        }
        if matches!(s.get(self.i), Some(b'e') | Some(b'E')) {
            self.i += 1;
            if matches!(s.get(self.i), Some(b'-') | Some(b'+')) {
                self.i += 1;
            }
            while matches!(s.get(self.i), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
        }
        std::str::from_utf8(&s[start..self.i])
            .ok()
            .and_then(|t| t.parse::<f32>().ok())
            .ok_or_else(|| format!("bad number at {start} in path data"))
    }
    /// Arc flags may be written without separators ("a1 1 0 01 5 5").
    fn flag(&mut self) -> Result<bool, String> {
        self.skip();
        match self.s.get(self.i) {
            Some(b'0') => {
                self.i += 1;
                Ok(false)
            }
            Some(b'1') => {
                self.i += 1;
                Ok(true)
            }
            _ => Err("bad arc flag".into()),
        }
    }
}

fn seg_count(len: f32) -> usize {
    (len / 2.5).clamp(6.0, 64.0) as usize
}

fn cubic(out: &mut Vec<P>, p0: P, c1: P, c2: P, p3: P) {
    let approx = dist(p0, c1) + dist(c1, c2) + dist(c2, p3);
    let n = seg_count(approx);
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1.0 - t;
        let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push([a * p0[0] + b * c1[0] + c * c2[0] + d * p3[0], a * p0[1] + b * c1[1] + c * c2[1] + d * p3[1]]);
    }
}

fn quad(out: &mut Vec<P>, p0: P, c: P, p2: P) {
    let n = seg_count(dist(p0, c) + dist(c, p2));
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let u = 1.0 - t;
        out.push([u * u * p0[0] + 2.0 * u * t * c[0] + t * t * p2[0], u * u * p0[1] + 2.0 * u * t * c[1] + t * t * p2[1]]);
    }
}

fn dist(a: P, b: P) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// SVG elliptical arc, endpoint parameterization (SVG spec F.6.5).
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<P>, p0: P, mut rx: f32, mut ry: f32, phi_deg: f32, large: bool, sweep: bool, p1: P) {
    if dist(p0, p1) < 1e-6 {
        return;
    }
    if rx.abs() < 1e-6 || ry.abs() < 1e-6 {
        out.push(p1);
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    let phi = phi_deg.to_radians();
    let (sp, cp) = phi.sin_cos();
    let dx = (p0[0] - p1[0]) / 2.0;
    let dy = (p0[1] - p1[1]) / 2.0;
    let x1 = cp * dx + sp * dy;
    let y1 = -sp * dx + cp * dy;
    let lam = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut co = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large == sweep {
        co = -co;
    }
    let cx1 = co * rx * y1 / ry;
    let cy1 = -co * ry * x1 / rx;
    let cx = cp * cx1 - sp * cy1 + (p0[0] + p1[0]) / 2.0;
    let cy = sp * cx1 + cp * cy1 + (p0[1] + p1[1]) / 2.0;
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let d = (ux * vx + uy * vy) / ((ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt());
        let a = d.clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            -a
        } else {
            a
        }
    };
    let t1 = ang(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dt = ang((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry) % TAU;
    if !sweep && dt > 0.0 {
        dt -= TAU;
    } else if sweep && dt < 0.0 {
        dt += TAU;
    }
    let n = seg_count(dt.abs() * rx.max(ry)).max(4);
    for k in 1..=n {
        let t = t1 + dt * k as f32 / n as f32;
        let (s, c) = t.sin_cos();
        out.push([cx + cp * rx * c - sp * ry * s, cy + sp * rx * c + cp * ry * s]);
    }
}

pub fn parse(d: &str) -> Result<Vec<Contour>, String> {
    let mut lx = Lexer { s: d.as_bytes(), i: 0 };
    let mut out: Vec<Contour> = vec![];
    let mut cur: Vec<P> = vec![];
    let mut pos: P = [0.0, 0.0];
    let mut start: P = [0.0, 0.0];
    let mut last_ctrl: Option<P> = None;
    let mut last_cmd = b' ';
    let flush = |cur: &mut Vec<P>, out: &mut Vec<Contour>, closed: bool| {
        if cur.len() >= 2 {
            out.push(Contour { pts: std::mem::take(cur), closed });
        } else {
            cur.clear();
        }
    };
    loop {
        let cmd = match lx.peek_cmd() {
            Some(c) => {
                lx.i += 1;
                c
            }
            None if lx.at_number() && last_cmd != b' ' => {
                // implicit repetition; M continues as L
                match last_cmd {
                    b'M' => b'L',
                    b'm' => b'l',
                    c => c,
                }
            }
            None => break,
        };
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { pos } else { [0.0, 0.0] };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                flush(&mut cur, &mut out, false);
                let p = [base[0] + lx.num()?, base[1] + lx.num()?];
                pos = p;
                start = p;
                cur.push(p);
                last_ctrl = None;
            }
            b'L' => {
                let p = [base[0] + lx.num()?, base[1] + lx.num()?];
                cur.push(p);
                pos = p;
                last_ctrl = None;
            }
            b'H' => {
                let x = lx.num()? + if rel { pos[0] } else { 0.0 };
                pos = [x, pos[1]];
                cur.push(pos);
                last_ctrl = None;
            }
            b'V' => {
                let y = lx.num()? + if rel { pos[1] } else { 0.0 };
                pos = [pos[0], y];
                cur.push(pos);
                last_ctrl = None;
            }
            b'C' => {
                let c1 = [base[0] + lx.num()?, base[1] + lx.num()?];
                let c2 = [base[0] + lx.num()?, base[1] + lx.num()?];
                let p = [base[0] + lx.num()?, base[1] + lx.num()?];
                if cur.is_empty() {
                    cur.push(pos);
                }
                cubic(&mut cur, pos, c1, c2, p);
                last_ctrl = Some(c2);
                pos = p;
            }
            b'S' => {
                let c1 = match (last_ctrl, last_cmd.to_ascii_uppercase()) {
                    (Some(c), b'C' | b'S') => [2.0 * pos[0] - c[0], 2.0 * pos[1] - c[1]],
                    _ => pos,
                };
                let c2 = [base[0] + lx.num()?, base[1] + lx.num()?];
                let p = [base[0] + lx.num()?, base[1] + lx.num()?];
                if cur.is_empty() {
                    cur.push(pos);
                }
                cubic(&mut cur, pos, c1, c2, p);
                last_ctrl = Some(c2);
                pos = p;
            }
            b'Q' => {
                let c = [base[0] + lx.num()?, base[1] + lx.num()?];
                let p = [base[0] + lx.num()?, base[1] + lx.num()?];
                if cur.is_empty() {
                    cur.push(pos);
                }
                quad(&mut cur, pos, c, p);
                last_ctrl = Some(c);
                pos = p;
            }
            b'T' => {
                let c = match (last_ctrl, last_cmd.to_ascii_uppercase()) {
                    (Some(c), b'Q' | b'T') => [2.0 * pos[0] - c[0], 2.0 * pos[1] - c[1]],
                    _ => pos,
                };
                let p = [base[0] + lx.num()?, base[1] + lx.num()?];
                if cur.is_empty() {
                    cur.push(pos);
                }
                quad(&mut cur, pos, c, p);
                last_ctrl = Some(c);
                pos = p;
            }
            b'A' => {
                let rx = lx.num()?;
                let ry = lx.num()?;
                let rot = lx.num()?;
                let large = lx.flag()?;
                let sweep = lx.flag()?;
                let p = [base[0] + lx.num()?, base[1] + lx.num()?];
                if cur.is_empty() {
                    cur.push(pos);
                }
                arc(&mut cur, pos, rx, ry, rot, large, sweep, p);
                last_ctrl = None;
                pos = p;
            }
            b'Z' => {
                flush(&mut cur, &mut out, true);
                pos = start;
                last_ctrl = None;
            }
            c => return Err(format!("unsupported path command '{}'", c as char)),
        }
        last_cmd = cmd;
    }
    flush(&mut cur, &mut out, false);
    Ok(out)
}

/// Built-in icon paths, drawn on a 100×100 box (y down). Used by the `icon` shape.
pub fn icon_path(name: &str) -> Option<&'static str> {
    Some(match name {
        "bolt" | "lightning" => "M60 2 L20 56 H45 L36 98 L82 38 H56 L68 2 Z",
        "moon" | "crescent" => "M64 6 A46 46 0 1 0 94 70 A38 38 0 1 1 64 6 Z",
        "star" => "M50 3 L61.8 36.6 L97.6 37.5 L69.1 59.4 L79.4 93.5 L50 73.2 L20.6 93.5 L30.9 59.4 L2.4 37.5 L38.2 36.6 Z",
        "heart" => "M50 92 C20 70 4 54 4 32 C4 14 18 4 32 4 C42 4 48 10 50 20 C52 10 58 4 68 4 C82 4 96 14 96 32 C96 54 80 70 50 92 Z",
        "trident" => "M46 34 H54 V98 H46 Z M14 8 L24 2 L27 32 C34 46 66 46 73 32 L76 2 L86 8 L82 38 C74 60 26 60 18 38 Z M43 10 L50 0 L57 10 V46 H43 Z",
        "crown" => "M10 78 L4 24 L28 46 L50 8 L72 46 L96 24 L90 78 Z M10 84 H90 V96 H10 Z",
        "sword" => "M46 2 H54 L57 64 H43 Z M28 64 H72 V71 H28 Z M45.5 71 H54.5 V88 H45.5 Z M42 88 H58 V97 H42 Z",
        "shield" => "M50 3 L91 16 C91 56 77 80 50 97 C23 80 9 56 9 16 Z",
        "bell" => "M50 6 C30 6 24 24 24 44 C24 62 14 70 9 79 H91 C86 70 76 62 76 44 C76 24 70 6 50 6 Z M39 84 A11 11 0 0 0 61 84 Z",
        "cherry" => "M8 72 A18 18 0 1 0 44 72 A18 18 0 1 0 8 72 Z M50 78 A18 18 0 1 0 86 78 A18 18 0 1 0 50 78 Z M24 56 Q34 22 70 6 L73 11 Q42 28 31 58 Z M66 62 Q62 32 70 8 L75 9 Q68 34 73 63 Z",
        "seven" => "M12 6 H88 V22 Q58 50 50 96 H28 Q36 56 64 26 H12 Z",
        "apple" => "M50 28 C38 16 8 18 8 52 C8 80 32 98 50 88 C68 98 92 80 92 52 C92 18 62 16 50 28 Z M48 28 Q46 12 56 2 L61 6 Q53 14 54 28 Z",
        "leaf" => "M8 92 C8 40 40 8 94 6 C92 60 60 92 8 92 Z",
        "drop" => "M50 2 C64 30 84 48 84 66 C84 86 68 98 50 98 C32 98 16 86 16 66 C16 48 36 30 50 2 Z",
        "coin" => "M50 2 A48 48 0 1 0 50.01 2 Z M50 14 A36 36 0 1 1 49.99 14 Z",
        "skull" => "M50 4 C24 4 8 22 8 46 C8 62 18 70 24 74 V90 H36 V80 H44 V92 H56 V80 H64 V90 H76 V74 C82 70 92 62 92 46 C92 22 76 4 50 4 Z M34 40 A10 11 0 1 0 34.01 40 Z M66 40 A10 11 0 1 0 66.01 40 Z M50 58 L44 68 H56 Z",
        "eye" => "M2 50 C22 18 78 18 98 50 C78 82 22 82 2 50 Z M50 30 A20 20 0 1 0 50.01 30 Z",
        "diamond" => "M22 8 H78 L98 34 L50 96 L2 34 Z",
        "horseshoe" => "M14 10 H34 V54 A16 16 0 0 0 66 54 V10 H86 V54 A36 36 0 0 1 14 54 Z",
        "clover" => "M32 30 A18 18 0 1 0 68 30 A18 18 0 1 0 32 30 Z M52 50 A18 18 0 1 0 88 50 A18 18 0 1 0 52 50 Z M32 70 A18 18 0 1 0 68 70 A18 18 0 1 0 32 70 Z M12 50 A18 18 0 1 0 48 50 A18 18 0 1 0 12 50 Z M47 60 Q50 84 64 98 L68 95 Q56 82 53 60 Z",
        "goblet" => "M20 6 H80 C80 40 67 56 54 60 V76 C54 81 64 85 72 90 V97 H28 V90 C36 85 46 81 46 76 V60 C33 56 20 40 20 6 Z",
        "chalice" => "M20 6 H80 C80 40 67 56 54 60 V76 C54 81 64 85 72 90 V97 H28 V90 C36 85 46 81 46 76 V60 C33 56 20 40 20 6 Z",
        "spiral" => "M50 50 m0 -6 a6 6 0 1 1 -6 6 a12 12 0 1 1 12 12 a18 18 0 1 1 -18 -18 a24 24 0 1 1 24 24 a30 30 0 1 1 -30 -30",
        "flame" => "M50 2 C58 24 80 36 80 64 C80 84 66 98 50 98 C34 98 20 84 20 64 C20 46 32 40 36 24 C42 34 44 40 46 46 C52 34 52 20 50 2 Z",
        "key" => "M30 6 A24 24 0 1 0 30.01 6 Z M30 20 A10 10 0 1 1 29.99 20 Z M48 44 L94 90 L86 98 L78 90 L72 96 L64 88 L70 82 L42 54 Z",
        "gem" => "M24 6 H76 L96 32 L50 96 L4 32 Z",
        "clasp" => "M50 4 C56 16 66 22 80 20 C92 19 98 10 98 10 C96 26 84 36 68 36 C62 36 58 40 56 46 L50 60 L44 46 C42 40 38 36 32 36 C16 36 4 26 2 10 C2 10 8 19 20 20 C34 22 44 16 50 4 Z M50 50 L57 66 L50 80 L43 66 Z",
        "rune" => "M34 2 H46 V98 H34 Z M46 30 L74 6 L82 14 L46 46 Z M46 56 L74 32 L82 40 L46 72 Z",
        _ => return None,
    })
}

pub const ICONS: &str = "goblet, bolt, moon, star, heart, trident, crown, sword, shield, bell, cherry, seven, apple, leaf, drop, coin, skull, eye, diamond, horseshoe, clover, spiral, flame, key, gem, rune, clasp";

/// Contours of an icon fitted to `size` (centered on origin).
pub fn icon(name: &str, size: f32) -> Option<Vec<Contour>> {
    let d = icon_path(name)?;
    let mut cs = parse(d).ok()?;
    let k = size / 100.0;
    for c in &mut cs {
        for p in &mut c.pts {
            *p = [(p[0] - 50.0) * k, (p[1] - 50.0) * k];
        }
    }
    Some(cs)
}

#[allow(dead_code)]
const _: f32 = PI;
