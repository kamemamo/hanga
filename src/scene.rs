//! 場面: 夕暮れの水辺、橋、遠くの山。長さはメートル、カメラは (0, 0, EYE) から +y を見る。
//! 縦の線が傾かないよう、見下ろさずに地平線の高さをずらす（建築写真のあおりと同じ）。

use crate::math::*;
use std::f32::consts::{PI, TAU};

pub const EYE: f32 = 7.0;
/// 焦点距離（紙の上の mm）
pub const FOCAL: f32 = 390.0;

/// 物の種類。色は持たない。どの版に彫るかは carve.rs で決める
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mat {
    Sky,
    Sun,
    Water,
    Mountain,
    Snow,
    Hill,
    FarTree,
    FarBank,
    Wall,
    Roof,
    WoodLit,
    WoodShade,
    WoodUnder,
    Deck,
    Bank,
    Trunk,
    Needles,
    Hull,
    HullIn,
    Straw,
    Skin,
    Red,
    Blue,
    Hat,
    Sail,
}

pub struct Tri {
    pub p: [V3; 3],
    pub label: u32,
}

/// 主版か色版に彫る、形の境目でない線
#[derive(Clone)]
pub struct Stroke {
    pub p: Vec<V3>,
    /// 紙の上の太さ（mm）
    pub w: f32,
    /// true なら濃藍の版、false なら主版
    pub blue: bool,
    /// 水面の線は、水の見えている所にだけ引く
    pub water: bool,
}

pub struct Scene {
    pub tris: Vec<Tri>,
    /// ラベル → 物の種類
    pub mats: Vec<Mat>,
    pub strokes: Vec<Stroke>,
}

pub const L_SKY: u32 = 0;
pub const L_WATER: u32 = 1;
pub const L_SUN: u32 = 2;

impl Scene {
    fn label(&mut self, m: Mat) -> u32 {
        self.mats.push(m);
        (self.mats.len() - 1) as u32
    }
    fn quad(&mut self, a: V3, b: V3, c: V3, d: V3, l: u32) {
        self.tris.push(Tri { p: [a, b, c], label: l });
        self.tris.push(Tri { p: [a, c, d], label: l });
    }
    fn line(&mut self, p: Vec<V3>, w: f32) {
        self.strokes.push(Stroke { p, w, blue: false, water: false });
    }

    /// 道筋に沿って太さの変わる丸い棒
    fn tube(&mut self, path: &[V3], rad: &[f32], l: u32) {
        const N: usize = 14;
        let ring = |i: usize| -> Vec<V3> {
            let a = path[i.saturating_sub(1)];
            let b = path[(i + 1).min(path.len() - 1)];
            let t = (b - a).unit();
            let up = if t.z.abs() > 0.9 { v3(1.0, 0.0, 0.0) } else { v3(0.0, 0.0, 1.0) };
            let u = t.cross(up).unit();
            let w = t.cross(u);
            (0..N)
                .map(|k| {
                    let (s, c) = (k as f32 / N as f32 * TAU).sin_cos();
                    path[i] + (u * c + w * s) * rad[i]
                })
                .collect()
        };
        let mut prev = ring(0);
        for i in 1..path.len() {
            let r = ring(i);
            for k in 0..N {
                let k2 = (k + 1) % N;
                self.quad(prev[k], prev[k2], r[k2], r[k], l);
            }
            prev = r;
        }
        for i in [0, path.len() - 1] {
            let r = ring(i);
            for k in 0..N {
                self.tris.push(Tri { p: [path[i], r[k], r[(k + 1) % N]], label: l });
            }
        }
    }

    fn ellipsoid(&mut self, c: V3, r: V3, l: u32) {
        let (nu, nv) = (24, 12);
        let p = |i: usize, j: usize| {
            let (a, b) = (i as f32 / nu as f32 * TAU, j as f32 / nv as f32 * PI);
            c + v3(r.x * a.cos() * b.sin(), r.y * a.sin() * b.sin(), r.z * b.cos())
        };
        for i in 0..nu {
            for j in 0..nv {
                self.quad(p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1), l);
            }
        }
    }

    /// 道筋に沿った角材。s は横の向き。上・手前・奥・下の面を別の面として分ける
    fn beam(&mut self, path: &[V3], s: V3, hw: f32, h: f32, top: Mat, near: Mat, under: Mat) {
        let l = [self.label(top), self.label(near), self.label(near), self.label(under)];
        let up = v3(0.0, 0.0, h);
        for w in path.windows(2) {
            let c = |p: V3| [p - s * hw, p + s * hw, p + s * hw + up, p - s * hw + up];
            let (a, b) = (c(w[0]), c(w[1]));
            self.quad(a[3], b[3], b[2], a[2], l[0]);
            self.quad(a[0], b[0], b[3], a[3], l[1]);
            self.quad(a[1], b[1], b[2], a[2], l[2]);
            self.quad(a[0], b[0], b[1], a[1], l[3]);
        }
    }

    fn house(&mut self, c: V3, w: f32, d: f32, h: f32, rh: f32) {
        let (wall, roof) = (self.label(Mat::Wall), self.label(Mat::Roof));
        let o = 0.6;
        let p = |x: f32, y: f32, z: f32| c + v3(x, y, z);
        self.quad(p(-w, -d, 0.0), p(w, -d, 0.0), p(w, -d, h), p(-w, -d, h), wall);
        for x in [-w, w] {
            self.quad(p(x, -d, 0.0), p(x, d, 0.0), p(x, d, h), p(x, -d, h), wall);
            self.tris.push(Tri { p: [p(x, -d, h), p(x, d, h), p(x, 0.0, h + rh)], label: wall });
        }
        for y in [-1.0, 1.0] {
            let y0 = y * (d + o);
            self.quad(p(-w - o, y0, h - 0.2), p(w + o, y0, h - 0.2), p(w + o, 0.0, h + rh), p(-w - o, 0.0, h + rh), roof);
        }
    }

    /// 旅人。裾の広い着物と、丸い笠
    fn person(&mut self, p: V3, cloth: Mat, lean: f32) {
        let k = 1.2; // 絵の中の人は、実際より少し大きく描く
        let l = self.label(cloth);
        let hd = self.label(Mat::Skin);
        let hat = self.label(Mat::Hat);
        let at = |x: f32, z: f32| p + v3(x, 0.0, z) * k;
        self.tube(&[at(0.0, 0.0), at(lean * 0.5, 0.7), at(lean, 1.3), at(lean, 1.42)], &[0.34 * k, 0.30 * k, 0.27 * k, 0.12 * k], l);
        self.ellipsoid(at(lean * 1.2, 1.56), v3(0.14, 0.14, 0.17) * k, hd);
        self.tube(&[at(lean * 1.2, 1.60), at(lean * 1.2, 1.86)], &[0.44 * k, 0.03], hat);
    }

    pub fn build() -> Scene {
        let mut s = Scene { tris: vec![], mats: vec![Mat::Sky, Mat::Water, Mat::Sun], strokes: vec![] };
        s.far();
        s.bridge();
        s.boats();
        s.pine();
        s.ripples();
        s
    }

    fn far(&mut self) {
        // 山: すそを引く円錐
        let (c, r0, h0) = (v3(560.0, 3400.0, 0.0), 1500.0f32, 600.0f32);
        let (mt, sn) = (self.label(Mat::Mountain), self.label(Mat::Snow));
        let height = |r: f32, a: f32| {
            let f = |r: f32| h0 * (1.0 - r / r0).max(0.0).powf(2.5);
            let ridge = 1.0 + 0.05 * (fbm(a * 5.0, r * 0.004, 3, 3) - 0.5) * smooth(60.0, 500.0, r);
            f(r.max(70.0 + 22.0 * (a * 3.0).sin())) * ridge
        };
        let (na, nr) = (720, 160);
        let pt = |i: usize, j: usize| {
            let (a, r) = (i as f32 / na as f32 * TAU, j as f32 / nr as f32 * r0);
            c + v3(a.cos() * r, a.sin() * r, height(r, a))
        };
        for i in 0..na {
            // 雪の下の端は、沢すじに沿ってぎざぎざに下がる
            let a = i as f32 / na as f32 * TAU;
            let t = (a * 11.0 / PI).fract();
            let depth = hash((a * 11.0 / PI) as i32, 1, 4);
            let snow_r = 190.0 + (90.0 + 190.0 * depth) * (1.0 - (2.0 * t - 1.0).abs());
            for j in 0..nr {
                let r = (j as f32 + 0.5) / nr as f32 * r0;
                let l = if r < snow_r { sn } else { mt };
                self.quad(pt(i, j), pt(i + 1, j), pt(i + 1, j + 1), pt(i, j + 1), l);
            }
        }
        // 低い山並みを 2 枚、書き割りのように立てる
        for (k, (y, h, seed)) in [(1500.0f32, 62.0f32, 21u32), (800.0, 22.0, 33)].into_iter().enumerate() {
            let l = self.label(Mat::Hill);
            let n = 400;
            let x = |i: usize| (i as f32 / n as f32 - 0.5) * y * 1.1;
            let z = |i: usize| {
                let u = x(i) / y;
                h * (0.15 + 1.1 * fbm(u * 9.0 + 5.0, 0.0, seed, 4)) * if k == 0 { smooth(0.10, -0.30, u) + 0.25 } else { 0.8 }
            };
            for i in 0..n {
                self.quad(v3(x(i), y, 0.0), v3(x(i + 1), y, 0.0), v3(x(i + 1), y, z(i + 1)), v3(x(i), y, z(i)), l);
            }
        }
        // 山すその平らな土地
        let l = self.label(Mat::Hill);
        self.quad(v3(-900.0, 214.0, 0.9), v3(900.0, 214.0, 0.9), v3(900.0, 1500.0, 0.9), v3(-900.0, 1500.0, 0.9), l);
        // 向こう岸: 土手、木立、家
        let mut r = Rng(40);
        let b = self.label(Mat::FarBank);
        let n = 120;
        let bx = |i: usize| -130.0 + 290.0 * i as f32 / n as f32;
        let bz = |i: usize| 1.0 + 1.6 * fbm(bx(i) * 0.05, 0.0, 8, 3);
        for i in 0..n {
            self.quad(v3(bx(i), 210.0, -0.1), v3(bx(i + 1), 210.0, -0.1), v3(bx(i + 1), 216.0, bz(i + 1)), v3(bx(i), 216.0, bz(i)), b);
        }
        for g in [-88.0, -62.0, -20.0, 24.0, 52.0, 96.0f32] {
            let l = self.label(Mat::FarTree);
            for _ in 0..7 {
                let (x, h) = (g + r.r(-9.0, 9.0), r.r(3.0, 6.5));
                self.ellipsoid(v3(x, 224.0 + r.r(-2.0, 2.0), h * 0.6), v3(r.r(2.4, 4.2), 2.0, h * 0.62), l);
            }
        }
        for (x, w) in [(-76.0, 5.0), (-49.0, 6.5), (-36.0, 4.5), (-4.0, 6.0), (10.0, 4.5), (38.0, 5.5), (70.0, 6.0), (82.0, 4.5f32)] {
            self.house(v3(x, 219.0, 1.4), w, 3.5, 2.6, 3.2);
        }
    }

    fn bridge(&mut self) {
        let (a, b) = (v3(-30.0, 27.0, 0.0), v3(37.0, 98.0, 0.0));
        let dir = (b - a).unit();
        let side = v3(-dir.y, dir.x, 0.0);
        let at = |t: f32| a + (b - a) * t + v3(0.0, 0.0, 3.2 + 8.2 * (PI * t.clamp(0.0, 1.0)).sin());
        let n = 72;
        let path: Vec<V3> = (0..=n).map(|i| at(i as f32 / n as f32)).collect();
        let hw = 2.4;
        let shift = |k: f32, z: f32| -> Vec<V3> { path.iter().map(|p| *p + side * k + v3(0.0, 0.0, z)).collect() };
        // 桁と橋板
        self.beam(&path, side, hw, 0.42, Mat::Deck, Mat::WoodLit, Mat::WoodUnder);
        for k in [-1.7, 0.0, 1.7] {
            self.beam(&shift(k, -0.6), side, 0.22, 0.6, Mat::WoodShade, Mat::WoodShade, Mat::WoodUnder);
        }
        // 欄干
        for k in [-hw + 0.12, hw - 0.12] {
            self.beam(&shift(k, 1.45), side, 0.13, 0.22, Mat::WoodLit, Mat::WoodLit, Mat::WoodUnder);
            self.beam(&shift(k, 0.92), side, 0.07, 0.14, Mat::WoodLit, Mat::WoodLit, Mat::WoodUnder);
            for i in 0..=24 {
                let l = self.label(Mat::WoodLit);
                let p = at(i as f32 / 24.0) + side * k;
                self.tube(&[p + v3(0.0, 0.0, 0.4), p + v3(0.0, 0.0, 1.5)], &[0.10, 0.10], l);
            }
        }
        // 橋脚
        for i in 1..10 {
            let p = at(i as f32 / 10.0);
            for k in [-1.9, 0.0, 1.9f32] {
                let l = self.label(if k < 0.0 { Mat::WoodLit } else { Mat::WoodShade });
                let q = p + side * k;
                self.tube(&[v3(q.x, q.y, -0.5) + side * (k * 0.12), v3(q.x, q.y, q.z - 0.5)], &[0.30, 0.27], l);
            }
            for f in [0.38, 0.78] {
                let z = p.z * f;
                let c = v3(p.x, p.y, z);
                self.beam(&[c - side * 2.7, c + side * 2.7], dir, 0.12, 0.34, Mat::WoodLit, Mat::WoodLit, Mat::WoodUnder);
            }
            let c = v3(p.x, p.y, p.z - 0.95);
            self.beam(&[c - side * 2.6, c + side * 2.6], dir, 0.2, 0.4, Mat::WoodLit, Mat::WoodLit, Mat::WoodUnder);
        }
        // 渡る人
        for (t, k, m, lean) in [
            (0.30, -0.6, Mat::Blue, 0.10),
            (0.355, 0.7, Mat::Red, 0.05),
            (0.47, -0.4, Mat::Red, -0.08),
            (0.56, 0.5, Mat::Blue, 0.12),
            (0.585, -0.7, Mat::Blue, 0.10),
            (0.70, 0.0, Mat::Red, -0.10f32),
        ] {
            self.person(at(t) + side * k + v3(0.0, 0.0, 0.42), m, lean);
        }
    }

    fn hull(&mut self, c: V3, yaw: f32, len: f32, k: f32) -> impl Fn(f32, f32, f32) -> V3 {
        let (sn, cs) = yaw.sin_cos();
        let to = move |x: f32, y: f32, z: f32| c + v3(x * cs - y * sn, x * sn + y * cs, z);
        let (out, inn, rim) = (self.label(Mat::Hull), self.label(Mat::HullIn), self.label(Mat::Hull));
        let n = 40;
        let u = |i: usize| i as f32 / n as f32 * 2.0 - 1.0;
        let half = |u: f32| k * (1.0 - u.abs().powf(2.6) * if u > 0.0 { 0.97 } else { 0.55 });
        let sheer = |u: f32| k * (0.62 + 1.15 * u.max(0.0).powi(3) + 0.45 * (-u).max(0.0).powi(3));
        let l2 = len / 2.0;
        for i in 0..n {
            let (a, b) = (u(i), u(i + 1));
            for s in [-1.0, 1.0] {
                let top = |u: f32| to(u * l2, s * half(u), sheer(u));
                let bot = |u: f32| to(u * l2 * 0.88, s * half(u) * 0.7, -0.1);
                let inr = |u: f32| to(u * l2 * 0.97, s * (half(u) - 0.09 * k).max(0.0), sheer(u) + 0.001);
                let flo = |u: f32| to(u * l2 * 0.9, 0.0, k * 0.2);
                self.quad(top(a), top(b), bot(b), bot(a), out);
                self.quad(top(a), top(b), inr(b), inr(a), rim);
                self.quad(inr(a), inr(b), flo(b), flo(a), inn);
            }
        }
        // 船尾の板
        self.quad(to(-l2, -half(-1.0), sheer(-1.0)), to(-l2, half(-1.0), sheer(-1.0)), to(-l2 * 0.88, half(-1.0) * 0.7, -0.1), to(-l2 * 0.88, -half(-1.0) * 0.7, -0.1), out);
        // 舷の板の継ぎ目
        for s in [-1.0, 1.0] {
            let p = (3..n - 1).map(|i| to(u(i) * l2 * 0.955, s * half(u(i)) * 0.89, sheer(u(i)) * 0.58)).collect();
            self.line(p, 0.2);
        }
        to
    }

    fn boats(&mut self) {
        // 手前の荷舟
        let to = self.hull(v3(-3.5, 34.0, 0.0), 0.22, 9.5, 0.95);
        for (x, z) in [(-0.9, 0.62), (0.3, 0.62), (1.5, 0.62), (-0.3, 1.15), (0.9, 1.15f32)] {
            let l = self.label(Mat::Straw);
            let (a, b) = (to(x, -0.62, z), to(x, 0.62, z));
            self.tube(&[a, a + (b - a) * 0.08, a + (b - a) * 0.92, b], &[0.24, 0.36, 0.36, 0.24], l);
            // 俵の口の渦と縄
            for rr in [0.10, 0.19] {
                let p = (0..=20).map(|i| (i as f32 / 20.0 * TAU).sin_cos()).map(|(s, c)| to(x + rr * c, -0.66, z + rr * s)).collect();
                self.line(p, 0.16);
            }
        }
        let p = to(-3.6, 0.0, 0.35);
        self.person(p, Mat::Blue, 0.12);
        let l = self.label(Mat::WoodLit);
        self.tube(&[to(-4.3, -0.75, -0.3), to(-3.1, -0.30, 4.4)], &[0.05, 0.04], l);
        // 腕
        let l = self.label(Mat::Skin);
        self.tube(&[p + v3(0.2, -0.25, 1.25), to(-3.72, -0.52, 1.72)], &[0.075, 0.06], l);
        // 遠くの帆舟
        for (x, y, h) in [(-52.0, 150.0, 8.5), (-33.0, 185.0, 7.5), (15.0, 165.0, 8.5f32)] {
            let to = self.hull(v3(x, y, 0.0), 0.1, 9.0, 1.0);
            let l = self.label(Mat::Sail);
            let q = |u: f32, v: f32| to(-0.3 + u * (2.3 - 0.2 * v) + 0.5 * (PI * v).sin(), 0.0, 1.3 + v * h);
            for i in 0..10 {
                let (v0, v1) = (i as f32 / 10.0, (i + 1) as f32 / 10.0);
                self.quad(q(-1.0, v0), q(1.0, v0), q(1.0, v1), q(-1.0, v1), l);
            }
            for u in [-0.33, 0.33] {
                self.line((0..=10).map(|i| q(u, i as f32 / 10.0) + v3(0.0, -0.3, 0.0)).collect(), 0.13);
            }
        }
    }

    fn pine(&mut self) {
        // 手前の岸
        let l = self.label(Mat::Bank);
        let (nx, ny) = (90, 70);
        let g = |i: usize, j: usize| {
            let (x, y) = (i as f32 / nx as f32 * 22.0, 13.0 + j as f32 / ny as f32 * 23.0);
            let shore = 5.0 + (y - 20.0) * 0.36 + 1.4 * fbm(y * 0.45, 0.0, 6, 3);
            v3(x, y, (1.9 * smooth(0.0, 5.0, x - shore) + 0.25 * fbm(x, y, 9, 2) * smooth(0.0, 1.0, x - shore)) - 0.12 * smooth(0.2, 0.0, x - shore) + 0.05)
        };
        for i in 0..nx {
            for j in 0..ny {
                if g(i, j).z.max(g(i + 1, j + 1).z) > 0.0 {
                    self.quad(g(i, j), g(i + 1, j), g(i + 1, j + 1), g(i, j + 1), l);
                }
            }
        }
        let mut r = Rng(900);
        for _ in 0..46 {
            let (x, y) = (r.r(6.5, 14.0), r.r(21.0, 31.0));
            let shore = 5.0 + (y - 20.0) * 0.36 + 0.7;
            if x < shore + 0.5 {
                continue;
            }
            let z = 1.9 * smooth(0.0, 5.0, x - shore) + 0.1;
            for k in -2..=2 {
                let (dx, h) = (k as f32 * r.r(0.05, 0.10), r.r(0.35, 0.65));
                self.line((0..=5).map(|i| i as f32 / 5.0).map(|t| v3(x + dx * t * (0.6 + t), y - 0.25, z + h * t)).collect(), 0.22);
            }
        }
        // 幹
        let l = self.label(Mat::Trunk);
        let key = [
            (v3(12.0, 27.0, 0.6), 0.85),
            (v3(11.6, 27.0, 1.9), 0.60),
            (v3(11.2, 27.0, 3.4), 0.48),
            (v3(11.9, 27.1, 5.6), 0.42),
            (v3(11.4, 27.2, 7.8), 0.36),
            (v3(10.2, 27.2, 9.8), 0.29),
            (v3(10.0, 27.2, 11.6), 0.20),
            (v3(9.3, 27.2, 12.9), 0.10),
        ];
        let (p, w) = curve(&key);
        self.tube(&p, &w, l);
        for i in (13..p.len() - 6).step_by(2) {
            // 樹皮: 鱗のような短い弧
            let (o, q) = (r.r(-0.6, 0.45), w[i]);
            let c = p[i] + v3(o * q, -q - 0.05, 0.0);
            self.line((0..=6).map(|k| k as f32 / 6.0 * PI).map(|a| c + v3(-a.cos() * q * 0.34, 0.0, -a.sin() * q * 0.42)).collect(), 0.26);
        }
        // 枝と、枝先の葉のかたまり
        let limbs: [(usize, V3, f32); 7] = [
            (18, v3(5.6, 26.3, 6.7), 1.7),
            (22, v3(15.4, 27.6, 7.4), 1.8),
            (28, v3(6.4, 26.6, 9.6), 1.5),
            (32, v3(13.6, 27.4, 10.5), 1.7),
            (38, v3(7.2, 26.8, 12.0), 1.25),
            (42, v3(11.8, 27.3, 13.1), 1.35),
            (47, v3(9.2, 27.1, 14.0), 1.2),
        ];
        for (i, end, size) in limbs {
            let i = i + 8;
            let a = p[i.min(p.len() - 1)];
            let lb = self.label(Mat::Trunk);
            let m = a + (end - a) * 0.5 + v3(0.0, 0.0, -0.35);
            let (bp, bw) = curve(&[(a, 0.17), (m, 0.12), (end, 0.05)]);
            self.tube(&bp, &bw, lb);
            for (dx, dz, k) in [(-0.95, -0.15, 0.72), (0.9, -0.1, 0.76), (0.0, 0.25, 1.0f32)] {
                let c = end + v3(dx * size, -0.25 * (1.0 - k) * 4.0, dz * size);
                let l = self.label(Mat::Needles);
                for q in 0..6 {
                    let u = q as f32 / 5.0 * 2.0 - 1.0;
                    let rr = size * k * 0.33 * (1.0 - 0.35 * u * u);
                    self.ellipsoid(c + v3(u * size * k * 0.72, 0.0, rr * 0.35 * hash(q, i as i32, 3)), v3(rr, 0.5, rr * 0.9), l);
                }
                // 松葉: 小さな扇
                let fans = (15.0 * size * k) as i32;
                for f in 0..fans {
                    let u = (f as f32 + r.f()) / fans as f32 * 2.0 - 1.0;
                    let o = c + v3(u * size * k * 0.86, -0.75, size * k * r.r(-0.20, 0.17));
                    for n in -2..=2 {
                        let ang = n as f32 * 0.38 + u * 0.35;
                        let len = size.sqrt() * 0.25;
                        self.line(vec![o, o + v3(ang.sin() * len * 0.5, 0.0, ang.cos() * len * 0.5), o + v3(ang.sin() * len, 0.0, ang.cos() * len)], 0.2);
                    }
                }
            }
        }
    }

    fn ripples(&mut self) {
        let mut r = Rng(5000);
        // 手前ほど間のあいた、ゆるい波の線
        for row in 0..34 {
            let v = 5.0 + row as f32 * 3.6; // 地平線からの距離（mm）
            let y = FOCAL * EYE / v;
            for _ in 0..5 {
                let (x0, len) = (r.r(-200.0, 190.0), r.r(10.0, 24.0) * (0.35 + v / 80.0));
                let ph = r.f() * TAU;
                if r.f() > 0.62 {
                    continue;
                }
                let p = (0..=30)
                    .map(|i| {
                        let sx = x0 + len * i as f32 / 30.0;
                        let dv = 0.010 * v * (sx / (1.2 + v * 0.055) + ph).sin();
                        let y2 = FOCAL * EYE / (v + dv);
                        v3(sx / FOCAL * y2, y2, 0.0)
                    })
                    .collect();
                self.strokes.push(Stroke { p, w: 0.16 + v * 0.0026, blue: true, water: true });
            }
            let _ = y;
        }
        // 荷舟と橋脚のまわりの水の輪
        for i in 1..10 {
            let t = i as f32 / 10.0;
            for k in [-1.9, 0.0, 1.9f32] {
                let c = v3(-30.0 + 67.0 * t - 0.727 * k * 1.12, 27.0 + 71.0 * t + 0.686 * k * 1.12, 0.0);
                for f in [1.0, 1.7] {
                    let p = (0..=24)
                        .map(|q| PI + (0.08 + 0.84 * q as f32 / 24.0) * PI)
                        .map(|a| c + v3(a.cos() * 0.75 * f, a.sin() * 0.62 * f, 0.0))
                        .collect();
                    self.strokes.push(Stroke { p, w: 0.24, blue: true, water: true });
                }
            }
        }
        for k in 1..3 {
            let f = 1.0 + 0.10 * k as f32;
            let p = (0..=40)
                .map(|i| PI + i as f32 / 40.0 * PI)
                .map(|a| v3(-3.5 + 5.0 * f * a.cos() * 0.97, 34.0 - 0.4 + 1.6 * f * a.sin() + 1.1 * a.cos() * f, 0.0))
                .collect();
            self.strokes.push(Stroke { p, w: 0.3, blue: true, water: true });
        }
    }
}

/// 太さ付きの点を通る Catmull-Rom 曲線（区間ごとに 8 分割）
fn curve(k: &[(V3, f32)]) -> (Vec<V3>, Vec<f32>) {
    let (mut p, mut w) = (vec![], vec![]);
    let g = |i: isize| k[i.clamp(0, k.len() as isize - 1) as usize];
    for i in 0..k.len() as isize - 1 {
        let (a, b, c, d) = (g(i - 1), g(i), g(i + 1), g(i + 2));
        for s in 0..8 {
            let t = s as f32 / 8.0;
            let q = b.0 * 2.0 + (c.0 - a.0) * t + (a.0 * 2.0 - b.0 * 5.0 + c.0 * 4.0 - d.0) * (t * t) + (b.0 * 3.0 - a.0 - c.0 * 3.0 + d.0) * (t * t * t);
            p.push(q * 0.5);
            w.push(lerp(b.1, c.1, t));
        }
    }
    p.push(k[k.len() - 1].0);
    w.push(k[k.len() - 1].1);
    (p, w)
}
