//! 彫る: 面の地図から、主版（墨の線）と色版 4 枚を作る。
//! 決まり: 1 枚の版には絵具が 1 色だけ。濃淡は、版の上で絵具を拭き取る「ぼかし」でしか付けられない。

use crate::math::*;
use crate::scene::*;
use crate::view::View;
use rayon::prelude::*;
use std::collections::HashMap;

pub const N: usize = 5;
pub const KEY: usize = 0;
pub const USU: usize = 1; // 薄藍
pub const BENI: usize = 2; // 紅
pub const KI: usize = 3; // 黄土
pub const KOI: usize = 4; // 濃藍
pub const NAMES: [&str; N] = ["主版", "薄藍", "紅", "黄土", "濃藍"];

pub struct Block {
    /// 彫り残した所（絵具が付く所）0〜1。縁の画素だけが中間の値になる
    pub cut: Vec<f32>,
    /// 版に置いた絵具の量 0〜1（ぼかし）
    pub ink: Vec<f32>,
}

/// どの面を、どの色版に彫るか
fn plates(m: Mat) -> &'static [usize] {
    use Mat::*;
    match m {
        Sky => &[USU, BENI, KOI],
        Sun => &[BENI],
        Water => &[USU, BENI, KOI],
        Mountain => &[USU, KOI],
        Snow | Sail | Wall => &[],
        Hill => &[USU],
        FarTree => &[USU, KI],
        FarBank => &[KI],
        Roof => &[USU, KOI],
        WoodLit | Straw | Hat | Hull => &[KI],
        Deck => &[],
        WoodShade => &[KI, USU],
        WoodUnder | HullIn => &[KI, KOI],
        Bank => &[KI, USU],
        Trunk => &[KI, BENI, USU],
        Needles => &[KI, KOI],
        Skin => &[],
        Red => &[BENI],
        Blue => &[KOI],
    }
}

/// ぼかし: 版の上の絵具の量。y は絵の上の端から、hz は地平線（mm）
fn bokashi(p: usize, m: Mat, y: f32, hz: f32, hmm: f32) -> f32 {
    use Mat::*;
    let d = y - hz; // 地平線から下へ
    match (p, m) {
        (USU, Sky) => smooth(hz - 34.0, 12.0, y) * 0.9,
        (BENI, Sky) => smooth(hz - 58.0, hz - 2.0, y) * 0.62,
        (KOI, Sky) => smooth(21.0, 1.0, y), // 一文字ぼかし
        (USU, Water) => lerp(0.16, 0.95, smooth(4.0, hmm - hz, d)),
        (BENI, Water) => smooth(30.0, 0.0, d) * 0.5,
        (KOI, Water) => smooth(hmm - hz - 34.0, hmm - hz, d) * 0.85,
        (KOI, Mountain) => smooth(hz - 6.0, hz - 56.0, y),
        (USU, Mountain) => smooth(hz + 2.0, hz - 22.0, y) * 0.75 + 0.25,
        (USU, Hill) => smooth(hz + 1.0, hz - 14.0, y) * 0.6 + 0.4,
        (USU, Trunk) => 0.75,
        (USU, Bank) => smooth(hmm - 48.0, hmm - 8.0, y),
        _ => 1.0,
    }
}

/// この面どうしの境目には線を彫らない（遠くは線を省く「没骨」）
fn soft(m: Mat) -> bool {
    use Mat::*;
    matches!(m, Sky | Water | Sun | Hill | Snow | FarTree | FarBank)
}

/// 何をどの版に彫るか
pub trait Plan: Sync {
    /// 画素 i を色版 p に彫り残すか
    fn on(&self, p: usize, i: usize) -> bool;
    /// 画素 i の、版 p の上の絵具の量
    fn ink(&self, p: usize, i: usize) -> f32;
    /// 隣り合う画素 a・b の境目に彫る線の太さ（mm）。0 なら彫らない。da・db は a と b の先（向こう側）の画素
    fn line(&self, a: usize, b: usize, da: usize, db: usize) -> f32;
}

/// 見本の場面の決め方
pub struct Sample<'a> {
    v: &'a View,
    mats: Vec<Mat>,
}
impl Sample<'_> {
    pub fn new<'a>(sc: &Scene, v: &'a View) -> Sample<'a> {
        Sample { v, mats: v.label.iter().map(|&l| sc.mats[l as usize]).collect() }
    }
}
impl Plan for Sample<'_> {
    fn on(&self, p: usize, i: usize) -> bool {
        plates(self.mats[i]).contains(&p)
    }
    fn ink(&self, p: usize, i: usize) -> f32 {
        let v = self.v;
        bokashi(p, self.mats[i], (i / v.w) as f32 / v.ppm, v.horizon, v.h as f32 / v.ppm)
    }
    fn line(&self, a: usize, b: usize, _: usize, _: usize) -> f32 {
        let v = self.v;
        if v.label[a] == v.label[b] || (soft(self.mats[a]) && soft(self.mats[b])) {
            return 0.0;
        }
        let (n, f) = (v.inv[a].max(v.inv[b]), v.inv[a].min(v.inv[b]));
        let dist = 1.0 / n.max(1e-6);
        if dist > 1000.0 {
            0.20
        } else if dist > 120.0 {
            0.15
        } else if f < n * 0.93 {
            lerp(0.46, 0.24, smooth(28.0, 95.0, dist)) // 外の輪郭
        } else {
            lerp(0.24, 0.15, smooth(28.0, 95.0, dist)) // 面の折れ目
        }
    }
}

/// power は筆の抑揚の強さ。0 なら、太さのそろった線
pub fn carve(plan: &impl Plan, strokes: &[Stroke], v: &View, frame: bool, power: f32) -> Vec<Block> {
    let (w, h, ppm) = (v.w, v.h, v.ppm);
    let mut out = vec![];

    // 主版
    let mut key = vec![0.0f32; w * h];
    for c in chains(plan, v, power) {
        engrave(&mut key, w, h, &c.0, &c.1);
    }
    // 匡郭: 絵を囲む枠の線
    let (a, bx, by) = (0.35 * ppm, w as f32 - 0.35 * ppm, h as f32 - 0.35 * ppm);
    if frame {
        engrave(&mut key, w, h, &[(a, a), (bx, a), (bx, by), (a, by), (a, a)], &[0.45 * ppm; 5]);
    }
    let mut blue = vec![0.0f32; w * h];
    for (i, s) in strokes.iter().enumerate() {
        for run in visible(s, v) {
            let n = run.len();
            // 彫刻刀の線: 入りと抜きが細い
            let wd: Vec<f32> = (0..n)
                .map(|k| {
                    let t = k as f32 / (n - 1) as f32;
                    s.w * ppm * (0.35 + 0.65 * (4.0 * t * (1.0 - t)).powf(0.45)) * (0.88 + 0.24 * noise(t * 5.0, i as f32, 2))
                })
                .collect();
            engrave(if s.blue { &mut blue } else { &mut key }, w, h, &run, &wd);
        }
    }
    out.push(Block { cut: key, ink: vec![1.0; w * h] });

    // 色版
    for p in 1..N {
        let mask: Vec<f32> = (0..w * h).into_par_iter().map(|i| plan.on(p, i) as u8 as f32).collect();
        let amt: Vec<f32> = (0..w * h)
            .into_par_iter()
            .map(|i| if mask[i] > 0.0 { plan.ink(p, i) } else { 0.0 })
            .collect();
        // 刃の丸みの分だけ角を丸める
        let sg = 0.17 * ppm;
        let (bm, ba) = (blur(&mask, w, h, sg), blur(&amt, w, h, sg));
        let mut cut: Vec<f32> = bm.par_iter().map(|&b| smooth(0.36, 0.64, b)).collect();
        let mut ink: Vec<f32> = bm.par_iter().zip(&ba).map(|(&m, &a)| if m > 1e-4 { a / m } else { 0.0 }).collect();
        if p == KOI {
            // 波の線は濃藍の版に。線の所は絵具を拭き取らない
            for i in 0..w * h {
                if blue[i] > 0.0 {
                    ink[i] = lerp(ink[i] * cut[i], 0.62f32.max(ink[i]), blue[i]);
                    cut[i] = cut[i].max(blue[i]);
                }
            }
        }
        out.push(Block { cut, ink });
    }
    out
}

/// 面の境目をたどって、なめらかで太さに抑揚のある線にする
fn chains(plan: &impl Plan, v: &View, power: f32) -> Vec<(Vec<(f32, f32)>, Vec<f32>)> {
    let (w, h, ppm) = (v.w as i32, v.h as i32, v.ppm);
    let at = |x: i32, y: i32| (y * w + x) as usize;
    // 境目の太さ（画素）を先に求めておく。横の辺（上と下の画素の間）と、縦の辺（左と右の画素の間）
    let grid = |hz: bool| -> Vec<f32> {
        (0..(w * h) as usize)
            .into_par_iter()
            .map(|b| {
                let (x, y) = (b as i32 % w, b as i32 / w);
                let (dx, dy) = if hz { (0, 1) } else { (1, 0) };
                if x < dx || y < dy {
                    return 0.0;
                }
                let c = |x: i32, y: i32| at(x.clamp(0, w - 1), y.clamp(0, h - 1));
                plan.line(c(x - dx, y - dy), b, c(x - 2 * dx, y - 2 * dy), c(x + dx, y + dy)) * ppm
            })
            .collect()
    };
    let (ghz, gvt) = (grid(true), grid(false));
    // 格子の角をつなぐ辺。右 0・下 1・左 2・上 3
    let dirs = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let edge = |x: i32, y: i32, d: usize| -> f32 {
        let (x, y, d) = match d {
            2 => (x - 1, y, 0),
            3 => (x, y - 1, 1),
            _ => (x, y, d),
        };
        if d == 0 {
            if x < 0 || x >= w || y < 1 || y >= h { 0.0 } else { ghz[at(x, y)] }
        } else if y < 0 || y >= h || x < 1 || x >= w {
            0.0
        } else {
            gvt[at(x, y)]
        }
    };
    let mut used: HashMap<(i32, i32, u8), ()> = HashMap::new();
    let id = |x: i32, y: i32, d: usize| match d {
        2 => (x - 1, y, 0),
        3 => (x, y - 1, 1),
        _ => (x, y, d as u8),
    };
    let mut res = vec![];
    for pass in 0..2 {
        for y in 0..=h {
            for x in 0..=w {
                let deg = (0..4).filter(|&d| edge(x, y, d) > 0.0).count();
                if deg == 0 || (pass == 0 && deg == 2) {
                    continue;
                }
                for d0 in 0..4 {
                    if edge(x, y, d0) <= 0.0 || used.contains_key(&id(x, y, d0)) {
                        continue;
                    }
                    let (mut cx, mut cy, mut d) = (x, y, d0);
                    let (mut p, mut wd) = (vec![(cx as f32, cy as f32)], vec![edge(x, y, d0)]);
                    loop {
                        used.insert(id(cx, cy, d), ());
                        wd.push(edge(cx, cy, d));
                        cx += dirs[d].0;
                        cy += dirs[d].1;
                        p.push((cx as f32, cy as f32));
                        let next: Vec<usize> = (0..4).filter(|&k| k != (d + 2) % 4 && edge(cx, cy, k) > 0.0).collect();
                        if next.len() != 1 || used.contains_key(&id(cx, cy, next[0])) {
                            break;
                        }
                        d = next[0];
                    }
                    if power > 0.0 {
                        res.push((p, wd));
                    } else if p.len() as f32 > 0.7 * ppm {
                        res.push(finish(p, wd, ppm, res.len() as f32));
                    }
                }
            }
        }
    }
    if power > 0.0 {
        return crate::fude::brush(res, v.w, v.h, ppm, power);
    }
    res
}

fn finish(p: Vec<(f32, f32)>, wd: Vec<f32>, ppm: f32, seed: f32) -> (Vec<(f32, f32)>, Vec<f32>) {
    let n = p.len();
    let closed = n > 8 && p[0] == p[n - 1];
    let r = ((0.42 * ppm) as isize).min(n as isize / 3).max(1);
    let get = |i: isize| -> usize { if closed { i.rem_euclid(n as isize - 1) as usize } else { i as usize } };
    let mut q = vec![];
    let mut o = vec![];
    for i in 0..n as isize {
        // 端に近づくほど窓を狭めて、線の端を動かさない
        let m = if closed { r } else { r.min(i).min(n as isize - 1 - i) };
        let (mut sx, mut sy, mut sw, mut s) = (0.0, 0.0, 0.0, 0.0);
        for k in -m..=m {
            let g = 1.0 + (std::f32::consts::PI * k as f32 / (m as f32 + 1.0)).cos();
            let j = get(i + k);
            sx += p[j].0 * g;
            sy += p[j].1 * g;
            sw += wd[j] * g;
            s += g;
        }
        q.push((sx / s, sy / s));
        // 筆の抑揚: 5 mm ほどの周期でゆっくり太る
        o.push(sw / s * lerp(0.72, 1.32, noise(i as f32 / (4.0 * ppm), seed * 1.7, 11)));
    }
    (q, o)
}

/// 線の、ほかの物に隠れていない部分
pub fn visible(s: &Stroke, v: &View) -> Vec<Vec<(f32, f32)>> {
    let mut runs = vec![];
    let mut cur: Vec<(f32, f32)> = vec![];
    let mut put = |c: &mut Vec<(f32, f32)>| {
        if c.len() >= 4 {
            runs.push(std::mem::take(c));
        }
        c.clear();
    };
    for k in s.p.windows(2) {
        if k[0].y.min(k[1].y) < v.cam.near {
            put(&mut cur);
            continue;
        }
        let (a, b) = (v.project(k[0]), v.project(k[1]));
        let n = ((a.0 - b.0).hypot(a.1 - b.1) / 1.5).ceil().max(1.0) as usize;
        for i in 0..n {
            let t = i as f32 / n as f32;
            let (x, y, inv) = (lerp(a.0, b.0, t), lerp(a.1, b.1, t), lerp(a.2, b.2, t));
            let ok = x >= 0.0 && y >= 0.0 && (x as usize) < v.w && (y as usize) < v.h && {
                let i = y as usize * v.w + x as usize;
                if s.water { v.label[i] == L_WATER } else { inv > v.inv[i] * 0.99 }
            };
            if ok {
                cur.push((x, y));
            } else {
                put(&mut cur);
            }
        }
    }
    put(&mut cur);
    runs
}

/// 太さの変わる線を彫り残す
pub fn engrave(img: &mut [f32], w: usize, h: usize, p: &[(f32, f32)], wd: &[f32]) {
    for k in 0..p.len() - 1 {
        let (a, b) = (p[k], p[k + 1]);
        let (ra, rb) = (wd[k] * 0.5, wd[k + 1] * 0.5);
        let m = ra.max(rb) + 1.0;
        let x0 = (a.0.min(b.0) - m).max(0.0) as usize;
        let x1 = ((a.0.max(b.0) + m).max(0.0) as usize).min(w - 1);
        let y0 = (a.1.min(b.1) - m).max(0.0) as usize;
        let y1 = ((a.1.max(b.1) + m).max(0.0) as usize).min(h - 1);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = (dx * dx + dy * dy).max(1e-9);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                let t = ((px * dx + py * dy) / l2).clamp(0.0, 1.0);
                let d = (px - dx * t).hypot(py - dy * t) - lerp(ra, rb, t);
                let c = (0.5 - d).clamp(0.0, 1.0);
                let o = &mut img[y * w + x];
                *o = o.max(c);
            }
        }
    }
}

pub fn blur(src: &[f32], w: usize, h: usize, sg: f32) -> Vec<f32> {
    let r = (sg * 3.0).ceil() as isize;
    let k: Vec<f32> = (-r..=r).map(|i| (-0.5 * (i as f32 / sg).powi(2)).exp()).collect();
    let s: f32 = k.iter().sum();
    let mut t = vec![0.0; w * h];
    t.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            *o = (-r..=r).map(|i| src[y * w + (x as isize + i).clamp(0, w as isize - 1) as usize] * k[(i + r) as usize]).sum::<f32>() / s;
        }
    });
    let mut u = vec![0.0; w * h];
    u.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            *o = (-r..=r).map(|i| t[(y as isize + i).clamp(0, h as isize - 1) as usize * w + x] * k[(i + r) as usize]).sum::<f32>() / s;
        }
    });
    u
}
