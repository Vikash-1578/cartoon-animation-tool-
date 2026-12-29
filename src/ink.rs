use crate::model::Vec2f;
use eframe::egui::Vec2 as V;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Path {
    Line,
    #[default]
    Smooth,
    Quadratic,
    Cubic,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Cap {
    Butt,
    Square,
    #[default]
    Round,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Join {
    Bevel,
    Miter,
    #[default]
    Round,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Ink {
    pub path: Path,
    pub cap: Cap,
    pub join: Join,
    pub start: f32,
    pub end: f32,
    pub smoothing: f32,
    pub limit: f32,
    pub closed: bool,
}
impl Default for Ink {
    fn default() -> Self {
        Self {
            path: Path::Smooth,
            cap: Cap::Round,
            join: Join::Round,
            start: 1.,
            end: 1.,
            smoothing: 0.85,
            limit: 4.,
            closed: false,
        }
    }
}
pub type Tri = [V; 3];
fn dot_distance(p: V, a: V, b: V) -> f32 {
    let d = b - a;
    (p - a - d * ((p - a).dot(d) / d.length_sq().max(1e-12)).clamp(0., 1.)).length()
}
// Test against the finite chord so collinear reversals are subdivided too.
fn cubic(out: &mut Vec<V>, [a, b, c, d]: [V; 4], depth: u8) {
    if out.len() >= 65536 {
        return;
    }
    if depth == 12 || dot_distance(b, a, d).max(dot_distance(c, a, d)) <= 0.2 {
        out.push(d);
        return;
    }
    let ab = (a + b) * 0.5;
    let bc = (b + c) * 0.5;
    let cd = (c + d) * 0.5;
    let l = (ab + bc) * 0.5;
    let r = (bc + cd) * 0.5;
    let m = (l + r) * 0.5;
    cubic(out, [a, ab, l, m], depth + 1);
    cubic(out, [m, r, cd, d], depth + 1)
}
impl Ink {
    pub fn flatten(self, points: &[Vec2f]) -> Vec<V> {
        let p: Vec<_> = points.iter().map(|p| V::new(p.x, p.y)).collect();
        if p.is_empty() || p.iter().any(|v| !v.is_finite() || v.length_sq() > 1e18) {
            return vec![];
        }
        let n = p.len();
        let mut out = vec![p[0]];
        let mut i = 0;
        while i + 1 < n && out.len() < 65536 {
            let a = p[i];
            let b = p[i + 1];
            match self.path {
                Path::Cubic if i + 3 < n => {
                    cubic(&mut out, [a, b, p[i + 2], p[i + 3]], 0);
                    i += 2
                }
                Path::Quadratic if i + 2 < n => {
                    let c = p[i + 2];
                    cubic(
                        &mut out,
                        [a, a + (b - a) * (2. / 3.), c + (b - c) * (2. / 3.), c],
                        0,
                    );
                    i += 1
                }
                Path::Smooth => {
                    let prev = if i == 0 && self.closed {
                        p[n - 1]
                    } else {
                        p[i.saturating_sub(1)]
                    };
                    let next = p
                        .get(i + 2)
                        .copied()
                        .unwrap_or(if self.closed { p[0] } else { b });
                    let k = self.smoothing.clamp(0., 1.) / 3.;
                    let len = (b - a).length();
                    let handle = |v: V, d: V| v * (k * len / (len + d.length()).max(1e-6));
                    cubic(
                        &mut out,
                        [
                            a,
                            a + handle(b - prev, a - prev),
                            b - handle(next - a, next - b),
                            b,
                        ],
                        0,
                    )
                }
                _ => out.push(b),
            }
            i += 1
        }
        if self.closed && n > 2 {
            let a = p[n - 1];
            let b = p[0];
            if self.path == Path::Smooth {
                let k = self.smoothing.clamp(0., 1.) / 3.;
                let l = (a - b).length();
                cubic(
                    &mut out,
                    [
                        a,
                        a + (b - p[n - 2]) * (k * l / (l + (a - p[n - 2]).length()).max(1e-6)),
                        b - (p[1] - a) * (k * l / (l + (p[1] - b).length()).max(1e-6)),
                        b,
                    ],
                    0,
                )
            } else {
                out.push(b)
            }
        }
        out.dedup_by(|a, b| (*a - *b).length_sq() < 1e-8);
        out
    }
    pub fn mesh(self, points: &[Vec2f], width: f32) -> Vec<Tri> {
        let mut p = self.flatten(points);
        if !self.closed && (self.start != 1. || self.end != 1.) && p.len() > 1 {
            let total: f32 = p.windows(2).map(|w| (w[1] - w[0]).length()).sum();
            let mut samples = vec![p[0]];
            for w in p.windows(2) {
                let d = w[1] - w[0];
                let steps = (d.length() / total * 24.).ceil().clamp(1., 24.) as usize;
                for j in 1..steps {
                    samples.push(w[0] + d * (j as f32 / steps as f32))
                }
                samples.push(w[1]);
            }
            p = samples;
        }
        let mut t = vec![];
        let n = p.len();
        let r = width.clamp(0., 2048.) * 0.5;
        if n == 0 || !r.is_finite() {
            return t;
        }
        if n == 1 {
            if self.cap == Cap::Round {
                arc(&mut t, p[0], V::X * r, std::f32::consts::TAU)
            }
            return t;
        }
        let mut dist = vec![0.];
        for w in p.windows(2) {
            dist.push(dist.last().unwrap() + (w[1] - w[0]).length())
        }
        let radii: Vec<_> = dist
            .iter()
            .map(|d| {
                let u = d / dist[n - 1];
                if self.closed {
                    r
                } else {
                    r * (1.
                        + (self.start.clamp(0., 4.) - 1.) * (1. - u).powi(3)
                        + (self.end.clamp(0., 4.) - 1.) * u.powi(3))
                }
            })
            .collect();
        let dir = |i: usize| (p[i + 1] - p[i]).normalized();
        for i in 0..n - 1 {
            let d = dir(i);
            let normal = d.rot90();
            let (ra, rb) = (radii[i], radii[i + 1]);
            let (mut a, mut b) = (p[i], p[i + 1]);
            let (l, h) = (normal * ra, normal * rb);
            if !self.closed && self.cap == Cap::Square {
                if i == 0 {
                    a -= d * ra
                }
                if i == n - 2 {
                    b += d * rb
                }
            }
            t.extend([[a + l, a - l, b + h], [a - l, b - h, b + h]]);
            if i > 0 || self.closed {
                let prev = dir(if i == 0 { n - 2 } else { i - 1 });
                let cross = prev.x * d.y - prev.y * d.x;
                let sign = cross.signum();
                let x = prev.rot90() * ra * sign;
                let y = l * sign;
                let cos = prev.dot(d);
                let ratio = (2. / (1. + cos).max(1e-8)).sqrt();
                match self.join {
                    Join::Round => arc(&mut t, a, x, cross.atan2(cos)),
                    Join::Miter if ratio <= self.limit.clamp(1., 16.) => {
                        let m = a + (x + y) / (1. + cos);
                        t.extend([[a, a + x, m], [a, m, a + y]])
                    }
                    _ => t.push([a, a + x, a + y]),
                }
            }
        }
        if !self.closed && self.cap == Cap::Round {
            arc(
                &mut t,
                p[0],
                -dir(0).rot90() * radii[0],
                std::f32::consts::PI,
            );
            arc(
                &mut t,
                p[n - 1],
                dir(n - 2).rot90() * radii[n - 1],
                std::f32::consts::PI,
            )
        }
        t
    }
}
fn arc(t: &mut Vec<Tri>, p: V, v: V, angle: f32) {
    let count = (angle.abs() * (v.length().max(1.) / 0.8).sqrt())
        .ceil()
        .clamp(1., 256.) as usize;
    let mut a = p + v;
    for i in 1..=count {
        let b = p + V::angled(v.angle() + angle * i as f32 / count as f32) * v.length();
        t.push([p, a, b]);
        a = b
    }
}
pub fn hit(tris: &[Tri], q: V, r: f32) -> bool {
    tris.iter().any(|&[a, b, c]| {
        let side = |x: V, y: V| (y - x).rot90().dot(q - x);
        let s = [side(a, b), side(b, c), side(c, a)];
        s.iter().all(|v| *v > 0.)
            || s.iter().all(|v| *v < 0.)
            || dot_distance(q, a, b)
                .min(dot_distance(q, b, c))
                .min(dot_distance(q, c, a))
                <= r
    })
}

// Merge spans before blending so transparent overlaps receive one coat.
pub fn coverage(tris: &[Tri], w: u32, h: u32, mut pixel: impl FnMut(i32, i32, f32)) {
    if tris.is_empty() {
        return;
    }
    let mut rows = std::collections::BTreeMap::<i32, Vec<(f32, f32)>>::new();
    for &[a, b, c] in tris {
        let lo = ((a.y.min(b.y).min(c.y) * 4.).floor() as i32).max(0);
        let hi = ((a.y.max(b.y).max(c.y) * 4.).ceil() as i32).min(h as i32 * 4);
        for j in lo..hi {
            let y = (j as f32 + 0.5) * 0.25;
            let mut l = w as f32;
            let mut r = 0f32;
            for (p, q) in [(a, b), (b, c), (c, a)] {
                if (p.y > y) != (q.y > y) {
                    let x = p.x + (q.x - p.x) * ((y - p.y) / (q.y - p.y));
                    l = l.min(x);
                    r = r.max(x);
                }
            }
            if l < r {
                rows.entry(j)
                    .or_default()
                    .push((l.max(0.), r.min(w as f32)))
            }
        }
    }
    let mut buf = vec![0f32; w as usize];
    let mut prev = -1;
    let mut low = w as usize;
    let mut high = 0;
    let mut flush = |y, buf: &mut [f32], low: usize, high: usize| {
        for (x, v) in buf.iter_mut().enumerate().take(high).skip(low) {
            if *v > 0. {
                pixel(x as i32, y, v.min(1.));
                *v = 0.;
            }
        }
    };
    for (j, mut spans) in rows {
        if j / 4 != prev {
            flush(prev, &mut buf, low, high);
            prev = j / 4;
            low = w as usize;
            high = 0
        }
        spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut last = 0f32;
        for (l, r) in spans {
            let l = l.max(last);
            if l >= r {
                continue;
            }
            last = r;
            let start = l as usize;
            let end = r.ceil() as usize;
            low = low.min(start);
            high = high.max(end);
            for (i, v) in buf[start..end].iter_mut().enumerate() {
                let x = (i + start) as f32;
                *v += (r.min(x + 1.) - l.max(x)) * 0.25;
            }
        }
    }
    flush(prev, &mut buf, low, high)
}

#[cfg(test)]
mod tests {
    use super::*;
    const P: fn(f32, f32) -> Vec2f = Vec2f::new;
    #[test]
    fn bezier_midpoints_and_endpoints() {
        for (path, points, y) in [
            (
                Path::Quadratic,
                vec![P(0., 0.), P(5., 20.), P(10., 0.)],
                10.,
            ),
            (
                Path::Cubic,
                vec![P(0., 0.), P(0., 20.), P(10., 20.), P(10., 0.)],
                15.,
            ),
        ] {
            let v = Ink {
                path,
                ..Default::default()
            }
            .flatten(&points);
            assert_eq!(v[0], V::ZERO);
            assert_eq!(*v.last().unwrap(), V::new(10., 0.));
            assert!(v.contains(&V::new(5., y)));
        }
    }
    #[test]
    fn cusp_and_bad_samples() {
        let ink = Ink {
            path: Path::Cubic,
            ..Default::default()
        };
        let v = ink.flatten(&[P(0., 0.), P(30., 0.), P(-30., 0.), P(0., 0.)]);
        assert!(v.iter().any(|p| p.x > 5.) && v.iter().any(|p| p.x < -5.));
        assert!(ink.mesh(&[P(f32::NAN, 0.)], 5.).is_empty());
        assert!(!ink.mesh(&[P(1., 1.); 4], 5.).is_empty());
    }
    #[test]
    fn outer_bend_is_covered_once() {
        let ink = Ink {
            path: Path::Line,
            ..Default::default()
        };
        let t = ink.mesh(&[P(10., 20.), P(30., 20.), P(30., 40.)], 12.);
        let mut samples = std::collections::HashMap::new();
        coverage(&t, 50, 50, |x, y, v| {
            assert!(samples.insert((x, y), v).is_none())
        });
        for key in [(32, 17), (28, 22), (5, 20), (30, 44)] {
            assert_eq!(samples.get(&key), Some(&1.))
        }
    }
    #[test]
    fn caps_taper_and_miter_limit() {
        let mut ink = Ink {
            path: Path::Line,
            cap: Cap::Butt,
            join: Join::Miter,
            limit: 2.,
            ..Default::default()
        };
        let p = [P(10., 10.), P(90., 10.)];
        let near = |ink: Ink, x, y| hit(&ink.mesh(&p, 10.), V::new(x, y), 0.01);
        assert!(!near(ink, 6., 6.));
        ink.cap = Cap::Square;
        assert!(near(ink, 6., 6.));
        ink.end = 0.;
        assert!(near(ink, 12., 14.) && !near(ink, 89., 14.));
        assert!(ink
            .mesh(&[p[0], p[1], P(10., 11.)], 10.)
            .iter()
            .flatten()
            .all(|v| v.length() < 101.));
    }
    #[test]
    fn legacy_and_styled_round_trip() {
        let mut s: crate::model::Stroke2D = serde_json::from_str(
            r#"{"id":2,"color":{"r":0,"g":0,"b":0,"a":128},"points":[],"thickness":2}"#,
        )
        .unwrap();
        assert!(s.ink.is_none());
        s.ink = Some(Ink {
            closed: true,
            ..Default::default()
        });
        let b = serde_json::to_vec(&s).unwrap();
        let loaded: crate::model::Stroke2D = serde_json::from_slice(&b).unwrap();
        assert!(loaded.ink.unwrap().closed);
    }
}

/// Keep only the affected nodes. Recompute from press positions to avoid drag drift.
pub struct NodeDrag {
    pub id: u32,
    pub origin: eframe::egui::Pos2,
    pub original: Vec<(usize, Vec2f)>,
}
impl NodeDrag {
    pub fn new(
        id: u32,
        points: &[Vec2f],
        i: usize,
        degree: usize,
        independent: bool,
        origin: eframe::egui::Pos2,
    ) -> Self {
        let linked = degree == 3 && i.is_multiple_of(3) && !independent;
        let radius = usize::from(linked);
        let original = (i.saturating_sub(radius)..=i + radius)
            .filter_map(|j| points.get(j).map(|&p| (j, p)))
            .collect();
        Self {
            id,
            origin,
            original,
        }
    }
    pub fn apply(&self, points: &mut [Vec2f], d: Vec2f) {
        for &(i, p) in &self.original {
            if let Some(v) = points.get_mut(i) {
                *v = Vec2f::new(p.x + d.x, p.y + d.y);
            }
        }
    }
}
#[test]
fn linked_anchor_preserves_tangents_without_drift() {
    let p = std::array::from_fn::<_, 7, _>(|i| Vec2f::new(i as f32, 0.));
    let mut q = p;
    let drag = NodeDrag::new(1, &p, 3, 3, false, Default::default());
    for _ in 0..20 {
        drag.apply(&mut q, Vec2f::ONE);
    }
    assert_eq!(q.map(|v| v.y), [0., 0., 1., 1., 1., 0., 0.]);
    drag.apply(&mut q, Vec2f::ZERO);
    assert_eq!(p, q);
    for (i, independent, n) in [(0, false, 2), (6, false, 2), (3, true, 1), (4, false, 1)] {
        assert_eq!(
            NodeDrag::new(1, &p, i, 3, independent, Default::default())
                .original
                .len(),
            n
        );
    }
}
