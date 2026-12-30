// The canvas: all drawing in memory, without a window. Pixels are premultiplied 0xAARRGGBB (BGRA in memory, as in a DIB).
use crate::geometry::Area;

/// A colour 0xAARRGGBB, alpha not premultiplied.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Color(pub u32);

impl Color {
    pub const fn rgb(c: u32) -> Color {
        Color(0xFF00_0000 | c)
    }
    pub fn alpha(self) -> u32 {
        self.0 >> 24
    }
    /// The same colour with its alpha times a number 0..1.
    pub fn scaled(self, k: f32) -> Color {
        let a = (self.alpha() as f32 * k.clamp(0.0, 1.0)).round() as u32;
        Color(a << 24 | self.0 & 0xFF_FFFF)
    }
    pub fn premul(self) -> u32 {
        let a = self.alpha();
        multiply(self.0 | 0xFF00_0000, a)
    }
    /// Relative luminance as WCAG has it.
    pub fn luminance(self) -> f32 {
        let k = |s: u32| {
            let c = ((self.0 >> s) & 255) as f32 / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * k(16) + 0.7152 * k(8) + 0.0722 * k(0)
    }
}

/// All four channels times a/255 with rounding (255 stays exactly 255).
#[inline(always)]
pub fn multiply(c: u32, a: u32) -> u32 {
    let mut rb = (c & 0x00FF_00FF) * a + 0x0080_0080;
    rb = ((rb + ((rb >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF;
    let mut ag = ((c >> 8) & 0x00FF_00FF) * a + 0x0080_0080;
    ag = (ag + ((ag >> 8) & 0x00FF_00FF)) & 0xFF00_FF00;
    rb | ag
}

/// A premultiplied source over a target with coverage 0..255.
#[inline(always)]
pub fn over(target: u32, source: u32, coverage: u32) -> u32 {
    let s = if coverage >= 255 { source } else { multiply(source, coverage) };
    let a = s >> 24;
    if a == 255 {
        s
    } else {
        s + multiply(target, 255 - a)
    }
}

/// Darkens the screen while selecting (56 % of the brightness), opaque.
#[inline(always)]
pub fn darken(c: u32) -> u32 {
    0xFF00_0000 | ((c >> 1 & 0x007F_7F7F) + (c >> 4 & 0x000F_0F0F))
}

/// A picture of its own (BGRA, premultiplied).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Picture {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Picture {
    pub fn blank(w: i32, h: i32, c: u32) -> Picture {
        let (w, h) = (w.max(0), h.max(0));
        Picture { w, h, px: vec![c; w as usize * h as usize] }
    }
    pub fn canvas(&mut self) -> Canvas<'_> {
        Canvas::fresh(self.w, self.h, &mut self.px)
    }
    pub fn obd(&self) -> Area {
        Area::fresh(0, 0, self.w, self.h)
    }
    pub fn at(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return 0;
        }
        self.px[(y * self.w + x) as usize]
    }
    pub fn crop(&self, o: Area) -> Picture {
        let o = o.intersection(self.obd());
        let mut v = Vec::with_capacity(o.w() as usize * o.h() as usize);
        for y in o.t..o.b {
            let z = (y * self.w + o.l) as usize;
            v.extend_from_slice(&self.px[z..z + o.w() as usize]);
        }
        Picture { w: o.w(), h: o.h(), px: v }
    }
    pub fn opaque(&self) -> bool {
        self.px.iter().all(|p| p >> 24 == 255)
    }
    /// Making smaller or larger: the area's average when smaller, bilinear when larger.
    pub fn resized(&self, w: i32, h: i32) -> Picture {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) == (self.w, self.h) || self.w == 0 || self.h == 0 {
            return self.clone();
        }
        let weights = |z: i32, d: i32| -> Vec<(usize, Vec<f32>)> {
            let k = z as f32 / d as f32;
            (0..d)
                .map(|i| {
                    let (s, half) = ((i as f32 + 0.5) * k, (k * 0.5).max(0.5));
                    let (since, after_it) = ((s - half).max(0.0), (s + half).min(z as f32));
                    let (a, b) = (since.floor() as i32, (after_it.ceil() as i32).min(z));
                    let mut v: Vec<f32> = (a..b).map(|x| ((x as f32 + 1.0).min(after_it) - (x as f32).max(since)).max(0.0)).collect();
                    let total: f32 = v.iter().sum::<f32>().max(1e-6);
                    v.iter_mut().for_each(|x| *x /= total);
                    (a as usize, v)
                })
                .collect()
        };
        let (vx, vy) = (weights(self.w, w), weights(self.h, h));
        let mut centre = vec![[0f32; 4]; w as usize * self.h as usize];
        for y in 0..self.h as usize {
            let r = &self.px[y * self.w as usize..(y + 1) * self.w as usize];
            for (x, (a, v)) in vx.iter().enumerate() {
                let c = &mut centre[y * w as usize + x];
                for (k, weight) in v.iter().enumerate() {
                    let p = r[a + k];
                    for (i, ci) in c.iter_mut().enumerate() {
                        *ci += ((p >> (i * 8)) & 255) as f32 * weight;
                    }
                }
            }
        }
        let mut px = Vec::with_capacity(w as usize * h as usize);
        for (a, v) in &vy {
            for x in 0..w as usize {
                let mut c = [0f32; 4];
                for (k, weight) in v.iter().enumerate() {
                    let s = &centre[(a + k) * w as usize + x];
                    for i in 0..4 {
                        c[i] += s[i] * weight;
                    }
                }
                px.push((0..4).fold(0, |z, i| z | (c[i].round().clamp(0.0, 255.0) as u32) << (i * 8)));
            }
        }
        Picture { w, h, px }
    }
}

/// A coverage mask (0..255) in a rectangle, for pen strokes and free shapes.
pub struct Mask {
    pub obd: Area,
    pub a: Vec<u8>,
}

impl Mask {
    pub fn new_item(obd: Area) -> Mask {
        Mask { obd, a: vec![0; obd.w().max(0) as usize * obd.h().max(0) as usize] }
    }

    /// A line with round ends; an overlap with the stroke before is not added up (the maximum is taken).
    pub fn segment(&mut self, a: (f32, f32), b: (f32, f32), thickness: f32) {
        let r = thickness * 0.5;
        let o = Area::fresh(
            (a.0.min(b.0) - r - 1.0).floor() as i32,
            (a.1.min(b.1) - r - 1.0).floor() as i32,
            (a.0.max(b.0) + r + 2.0).ceil() as i32,
            (a.1.max(b.1) + r + 2.0).ceil() as i32,
        )
        .intersection(self.obd);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let dd = (dx * dx + dy * dy).max(1e-9);
        for y in o.t..o.b {
            let z = ((y - self.obd.t) * self.obd.w()) as usize;
            for x in o.l..o.r {
                let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                let t = ((px * dx + py * dy) / dd).clamp(0.0, 1.0);
                let (ex, ey) = (px - dx * t, py - dy * t);
                let p = r + 0.5 - (ex * ex + ey * ey).sqrt();
                if p > 0.0 {
                    let c = &mut self.a[z + (x - self.obd.l) as usize];
                    *c = (*c).max((p.min(1.0) * 255.0 + 0.5) as u8);
                }
            }
        }
    }

    pub fn polyline(&mut self, body: &[(f32, f32)], thickness: f32) {
        if body.len() == 1 {
            self.segment(body[0], body[0], thickness);
        }
        for d in body.windows(2) {
            self.segment(d[0], d[1], thickness);
        }
    }

    /// A filled polygon (non-zero winding), 4 sub-rows and exact horizontal coverage.
    pub fn work(&mut self, body: &[(f32, f32)]) {
        if body.len() < 3 {
            return;
        }
        const N: usize = 4;
        let w = self.obd.w() as usize;
        let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::with_capacity(body.len());
        for i in 0..body.len() {
            let (a, b) = (body[i], body[(i + 1) % body.len()]);
            if a.1 < b.1 {
                edges.push((a.1, b.1, a.0, (b.0 - a.0) / (b.1 - a.1), 1));
            } else if a.1 > b.1 {
                edges.push((b.1, a.1, b.0, (a.0 - b.0) / (a.1 - b.1), -1));
            }
        }
        edges.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut total = vec![0f32; w + 2];
        let mut crossings: Vec<(f32, i32)> = Vec::new();
        for r in 0..self.obd.h() {
            let y0 = (self.obd.t + r) as f32;
            let end = edges.partition_point(|h| h.0 < y0 + 1.0);
            if !edges[..end].iter().any(|h| h.1 > y0) {
                continue;
            }
            total.iter_mut().for_each(|s| *s = 0.0);
            for k in 0..N {
                let y = y0 + (k as f32 + 0.5) / N as f32;
                crossings.clear();
                crossings.extend(edges[..end].iter().filter(|h| h.0 <= y && y < h.1).map(|h| (h.2 + (y - h.0) * h.3 - self.obd.l as f32, h.4)));
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut v = 0;
                for i in 0..crossings.len().saturating_sub(1) {
                    v += crossings[i].1;
                    if v != 0 {
                        let (a, b) = (crossings[i].0.clamp(0.0, w as f32), crossings[i + 1].0.clamp(0.0, w as f32));
                        if b > a {
                            let (ia, ib) = (a as usize, b as usize);
                            if ia == ib {
                                total[ia] += b - a;
                            } else {
                                total[ia] += ia as f32 + 1.0 - a;
                                total[ia + 1..ib].iter_mut().for_each(|s| *s += 1.0);
                                total[ib] += b - ib as f32;
                            }
                        }
                    }
                }
            }
            for x in 0..w {
                let p = (total[x] * 255.0 / N as f32 + 0.5) as u32;
                let c = &mut self.a[r as usize * w + x];
                *c = (*c).max(p.min(255) as u8);
            }
        }
    }

    pub fn v(&self, x: i32, y: i32) -> u8 {
        if self.obd.holds_point(x, y) {
            self.a[((y - self.obd.t) * self.obd.w() + x - self.obd.l) as usize]
        } else {
            0
        }
    }
}

pub struct Canvas<'a> {
    pub w: i32,
    pub h: i32,
    pub px: &'a mut [u32],
    pub clip: Area,
}

impl<'a> Canvas<'a> {
    pub fn fresh(w: i32, h: i32, px: &'a mut [u32]) -> Canvas<'a> {
        assert!(px.len() >= w as usize * h as usize);
        Canvas { w, h, px, clip: Area::fresh(0, 0, w, h) }
    }

    pub fn whole(&self) -> Area {
        Area::fresh(0, 0, self.w, self.h)
    }

    /// Sets the clip (always within the canvas) and returns the one before.
    pub fn clip(&mut self, o: Area) -> Area {
        let previous = self.clip;
        self.clip = o.intersection(self.whole());
        previous
    }

    pub fn row(&mut self, y: i32, l: i32, r: i32) -> &mut [u32] {
        let z = (y * self.w) as usize;
        &mut self.px[z + l as usize..z + r as usize]
    }

    pub fn erase(&mut self, o: Area, c: u32) {
        let o = o.intersection(self.clip);
        for y in o.t..o.b {
            self.row(y, o.l, o.r).fill(c);
        }
    }

    pub fn fill_area(&mut self, o: Area, f: Color) {
        let o = o.intersection(self.clip);
        let c = f.premul();
        for y in o.t..o.b {
            if f.alpha() == 255 {
                self.row(y, o.l, o.r).fill(c);
            } else {
                self.row(y, o.l, o.r).iter_mut().for_each(|p| *p = over(*p, c, 255));
            }
        }
    }

    /// What the rounded shapes share: the distance from the outline turned into coverage.
    fn distance_field(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, border: f32, f: Color, coverage: impl Fn(f32) -> f32, hollow: bool) {
        if w <= 0.0 || h <= 0.0 || f.alpha() == 0 {
            return;
        }
        let r = r.clamp(0.0, w.min(h) * 0.5);
        let (cx, cy, px, py) = (x + w * 0.5, y + h * 0.5, w * 0.5 - r, h * 0.5 - r);
        let o = Area::fresh((x - border).floor() as i32, (y - border).floor() as i32, (x + w + border).ceil() as i32, (y + h + border).ceil() as i32).intersection(self.clip);
        let c = f.premul();
        // the inside, where the coverage no longer changes: columns and rows further than r + edge from the side
        let inside = Area::fresh((x + r + border).ceil() as i32 + 1, (y + r + border).ceil() as i32 + 1, (x + w - r - border).floor() as i32 - 1, (y + h - r - border).floor() as i32 - 1);
        for yy in o.t..o.b {
            let dy = (yy as f32 + 0.5 - cy).abs() - py;
            let centre = yy >= inside.t && yy < inside.b && inside.l < inside.r;
            let z = (yy * self.w) as usize;
            let mut xx = o.l;
            while xx < o.r {
                if centre && xx >= inside.l && xx < inside.r {
                    let k = inside.r.min(o.r);
                    if !hollow {
                        let u = &mut self.px[z + xx as usize..z + k as usize];
                        if c >> 24 == 255 {
                            u.fill(c);
                        } else {
                            u.iter_mut().for_each(|p| *p = over(*p, c, 255));
                        }
                    }
                    xx = k;
                    continue;
                }
                let qx = (xx as f32 + 0.5 - cx).abs() - px;
                let qy = dy;
                let d = if qx > 0.0 && qy > 0.0 { (qx * qx + qy * qy).sqrt() - r } else { qx.max(qy) - r };
                let p = coverage(d);
                if p > 0.0 {
                    let i = z + xx as usize;
                    self.px[i] = over(self.px[i], c, (p.min(1.0) * 255.0 + 0.5) as u32);
                }
                xx += 1;
            }
        }
    }

    /// A rounded rectangle.
    pub fn rounded(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, f: Color) {
        self.distance_field(x, y, w, h, r, 1.0, f, |d| 0.5 - d, false);
    }

    /// An outline `hr` thick, inwards.
    pub fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, hr: f32, f: Color) {
        self.distance_field(x, y, w, h, r, hr + 1.0, f, move |d| 0.5 - ((d + hr * 0.5).abs() - hr * 0.5), true);
    }

    /// A soft shadow under a rounded shape.
    pub fn shadow(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, spread: f32, f: Color) {
        self.distance_field(x, y, w, h, r.max(spread * 0.5), spread, f, move |d| { let t = ((spread - d) / (2.0 * spread)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }, false);
    }

    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, f: Color) {
        self.rounded(cx - r, cy - r, 2.0 * r, 2.0 * r, r, f);
    }

    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, hr: f32, f: Color) {
        self.outline(cx - r, cy - r, 2.0 * r, 2.0 * r, r, hr, f);
    }

    /// An ellipse in a rectangle, filled or with an outline.
    pub fn ellipse(&mut self, x: f32, y: f32, w: f32, h: f32, thickness: Option<f32>, f: Color) {
        let (rx, ry, cx, cy) = (w * 0.5, h * 0.5, x + w * 0.5, y + h * 0.5);
        if rx < 0.5 || ry < 0.5 {
            return;
        }
        let o = Area::fresh(x.floor() as i32 - 1, y.floor() as i32 - 1, (x + w).ceil() as i32 + 1, (y + h).ceil() as i32 + 1).intersection(self.clip);
        let c = f.premul();
        let d = |px: f32, py: f32, rx: f32, ry: f32| {
            let (u, v) = (px / rx, py / ry);
            let k = (u * u + v * v).sqrt();
            let g = ((u / rx).powi(2) + (v / ry).powi(2)).sqrt().max(1e-6);
            (k - 1.0) * k / g
        };
        for yy in o.t..o.b {
            for xx in o.l..o.r {
                let (px, py) = (xx as f32 + 0.5 - cx, yy as f32 + 0.5 - cy);
                let mut p = (0.5 - d(px, py, rx, ry)).clamp(0.0, 1.0);
                if let Some(hr) = thickness {
                    if rx > hr && ry > hr {
                        p -= (0.5 - d(px, py, rx - hr, ry - hr)).clamp(0.0, 1.0);
                    }
                }
                if p > 0.0 {
                    let i = (yy * self.w + xx) as usize;
                    self.px[i] = over(self.px[i], c, (p * 255.0 + 0.5) as u32);
                }
            }
        }
    }

    pub fn mask(&mut self, m: &Mask, f: Color) {
        let o = m.obd.intersection(self.clip);
        let c = f.premul();
        for y in o.t..o.b {
            let zm = ((y - m.obd.t) * m.obd.w() - m.obd.l) as isize;
            for x in o.l..o.r {
                let p = m.a[(zm + x as isize) as usize] as u32;
                if p > 0 {
                    let i = (y * self.w + x) as usize;
                    self.px[i] = over(self.px[i], c, p);
                }
            }
        }
    }

    /// A highlighter: on a light ground the colours multiply (black text stays black), on a dark one the colour shows through.
    pub fn highlight(&mut self, body: &[(f32, f32)], thickness: f32, f: Color) {
        if body.is_empty() {
            return;
        }
        let o = Self::wrapper(body, thickness * 0.5).intersection(self.clip);
        if o.is_void() {
            return;
        }
        let mut m = Mask::new_item(o);
        m.polyline(body, thickness);
        for y in o.t..o.b {
            for x in o.l..o.r {
                let a = m.v(x, y) as u32;
                if a == 0 {
                    continue;
                }
                let i = (y * self.w + x) as usize;
                let d = self.px[i];
                let brightness = (d >> 16 & 255) * 77 + (d >> 8 & 255) * 150 + (d & 255) * 29 >> 8;
                let k = |s: u32| {
                    let (z, c) = (d >> s & 255, f.0 >> s & 255);
                    let ours = z * c / 255;
                    let over = (z * 190 + c * 65) / 255;
                    let v = (ours * brightness + over * (255 - brightness)) / 255;
                    ((z * (255 - a) + v * a) / 255) << s
                };
                self.px[i] = d & 0xFF00_0000 | k(16) | k(8) | k(0);
            }
        }
    }

    fn wrapper(body: &[(f32, f32)], r: f32) -> Area {
        let m = |f: fn(f32, f32) -> f32, k: usize| body.iter().map(|b| if k == 0 { b.0 } else { b.1 }).reduce(f).unwrap_or(0.0);
        Area::fresh((m(f32::min, 0) - r).floor() as i32 - 1, (m(f32::min, 1) - r).floor() as i32 - 1, (m(f32::max, 0) + r).ceil() as i32 + 2, (m(f32::max, 1) + r).ceil() as i32 + 2)
    }

    /// A broken line with round joints (the whole stroke has one opacity).
    pub fn line_item(&mut self, body: &[(f32, f32)], thickness: f32, f: Color) {
        if body.is_empty() {
            return;
        }
        let o = Self::wrapper(body, thickness * 0.5).intersection(self.clip);
        if o.is_void() {
            return;
        }
        let mut m = Mask::new_item(o);
        m.polyline(body, thickness);
        self.mask(&m, f);
    }

    pub fn work(&mut self, body: &[(f32, f32)], f: Color) {
        let o = Self::wrapper(body, 0.0).intersection(self.clip);
        if o.is_void() {
            return;
        }
        let mut m = Mask::new_item(o);
        m.work(body);
        self.mask(&m, f);
    }

    /// A picture at (x, y) with an overall opacity.
    pub fn picture(&mut self, z: &Picture, x: i32, y: i32, alpha: f32) {
        let o = Area::fresh(x, y, x + z.w, y + z.h).intersection(self.clip);
        let a = (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        for yy in o.t..o.b {
            let zz = ((yy - y) * z.w + o.l - x) as usize;
            let source = &z.px[zz..zz + o.w() as usize];
            let zc = (yy * self.w) as usize;
            for (c, s) in self.px[zc + o.l as usize..zc + o.r as usize].iter_mut().zip(source) {
                *c = over(*c, *s, a);
            }
        }
    }

    /// A picture clipped to a rounded rectangle.
    pub fn rounded_picture(&mut self, z: &Picture, x: i32, y: i32, r: f32, alpha: f32) {
        let o = Area::fresh(x, y, x + z.w, y + z.h).intersection(self.clip);
        let (w, h) = (z.w as f32, z.h as f32);
        let r = r.min(w * 0.5).min(h * 0.5);
        for yy in o.t..o.b {
            for xx in o.l..o.r {
                let (fx, fy) = ((xx - x) as f32 + 0.5, (yy - y) as f32 + 0.5);
                let (dx, dy) = ((fx - w * 0.5).abs() - w * 0.5 + r, (fy - h * 0.5).abs() - h * 0.5 + r);
                let p = if dx > 0.0 && dy > 0.0 { (r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) } else { 1.0 };
                let i = (yy * self.w + xx) as usize;
                self.px[i] = over(self.px[i], z.px[((yy - y) * z.w + xx - x) as usize], (p * alpha * 255.0 + 0.5) as u32);
            }
        }
    }
}

/// Three passes of a box average (almost a Gaussian blur), for glass under a toolbar.
pub fn blurred(o: &mut Picture, r: i32) {
    if r < 1 || o.w < 2 || o.h < 2 {
        return;
    }
    let (w, h) = (o.w as usize, o.h as usize);
    let mut b = vec![0u32; w * h];
    let pass = |z: &[u32], c: &mut [u32], n: usize, m: usize, r: usize| {
        // z in rows of length n, the result is written turned (n × m), so two calls give the original orientation back
        for y in 0..m {
            let rad = &z[y * n..(y + 1) * n];
            let mut s = [0u32; 3];
            let kus = |p: u32| [p & 255, p >> 8 & 255, p >> 16 & 255];
            for i in 0..=2 * r {
                let k = kus(rad[i.saturating_sub(r).min(n - 1)]);
                (0..3).for_each(|j| s[j] += k[j]);
            }
            let d = 2 * r as u32 + 1;
            for x in 0..n {
                c[x * m + y] = 0xFF00_0000 | (s[2] / d) << 16 | (s[1] / d) << 8 | s[0] / d;
                let (add_use, minus) = (kus(rad[(x + r + 1).min(n - 1)]), kus(rad[x.saturating_sub(r)]));
                (0..3).for_each(|j| s[j] = s[j] + add_use[j] - minus[j]);
            }
        }
    };
    for _ in 0..3 {
        pass(&o.px, &mut b, w, h, r as usize);
        pass(&b, &mut o.px, h, w, r as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiply_and_over() {
        assert_eq!(multiply(0xFFFF_FFFF, 255), 0xFFFF_FFFF);
        assert_eq!(multiply(0xFFFF_FFFF, 0), 0);
        for a in 0..=255u32 {
            let v = over(0xFF20_4060, Color(a << 24 | 0xFF_8000).premul(), 255);
            assert_eq!(v >> 24, 255, "nepriehľadné ostane nepriehľadné pri alfe {a}");
        }
        assert_eq!(over(0xFF00_0000, 0xFFFF_FFFF, 255), 0xFFFF_FFFF);
    }

    #[test]
    fn shapes_and_clip() {
        let mut o = Picture::blank(40, 40, 0xFF00_0000);
        let mut p = o.canvas();
        p.clip(Area::fresh(0, 0, 20, 40));
        p.rounded(5.0, 5.0, 30.0, 30.0, 6.0, Color::rgb(0xFF_FFFF));
        assert_eq!(o.at(10, 20), 0xFFFF_FFFF);
        assert_eq!(o.at(25, 20), 0xFF00_0000, "za orezom sa nekreslí");
        assert_eq!(o.at(5, 5), 0xFF00_0000, "roh je zaoblený");
        assert_eq!(o.at(5, 20), 0xFFFF_FFFF, "hrana na celom bode je ostrá");
        assert_eq!(o.at(4, 20), 0xFF00_0000);
    }

    #[test]
    fn an_outline_goes_inwards_and_the_middle_is_empty() {
        let mut o = Picture::blank(60, 60, 0xFF00_0000);
        o.canvas().outline(10.0, 10.0, 40.0, 40.0, 0.0, 2.0, Color::rgb(0xFF_FFFF));
        assert_eq!([9, 10, 11, 12, 30].map(|x| o.at(x, 30) & 255), [0, 255, 255, 0, 0]);
    }

    #[test]
    fn polygon_and_line() {
        let mut m = Mask::new_item(Area::fresh(0, 0, 20, 20));
        m.work(&[(2.0, 2.0), (18.0, 2.0), (18.0, 18.0), (2.0, 18.0)]);
        assert_eq!((m.v(1, 10), m.v(2, 10), m.v(17, 10), m.v(18, 10)), (0, 255, 255, 0));
        let mut m = Mask::new_item(Area::fresh(0, 0, 20, 20));
        m.work(&[(2.5, 2.0), (18.0, 2.0), (18.0, 18.0), (2.5, 18.0)]);
        assert!((m.v(2, 10) as i32 - 128).abs() < 3);
        m.segment((0.0, 10.0), (20.0, 10.0), 4.0);
        assert_eq!(m.v(0, 10), 255);
    }

    #[test]
    fn shrinking_keeps_the_average() {
        let mut o = Picture::blank(8, 8, 0xFF00_0000);
        for i in 0..64 {
            if i % 2 == 0 {
                o.px[i] = 0xFFFF_FFFF;
            }
        }
        let z = o.resized(2, 2);
        assert!(z.px.iter().all(|p| (p & 255) >= 126 && (p & 255) <= 129 && p >> 24 == 255), "{:x?}", z.px);
        let v = Picture::blank(3, 3, 0xFF11_2233).resized(9, 7);
        assert!(v.px.iter().all(|p| *p == 0xFF11_2233));
    }

    #[test]
    fn blurring_one_color_changes_nothing() {
        let mut o = Picture::blank(31, 17, 0xFF40_5060);
        blurred(&mut o, 5);
        assert!(o.px.iter().all(|p| *p == 0xFF40_5060));
    }
}
