//! 摺る: 和紙の上に、版を 1 枚ずつ重ねる。

use crate::carve::*;
use crate::ink::*;
use crate::math::*;
use crate::view::View;
use rayon::prelude::*;

/// 摺りの手ざわり。どれも切れる
#[derive(Clone, Copy)]
pub struct Touch {
    pub grain: f32,
    pub baren: f32,
    pub paper: f32,
    pub zure: f32,
    /// 摺る力のむら（0〜1）
    pub mura: f32,
    /// 何枚目の紙か（1 から）と、1 枚ごとの違いの強さ（0 なら、どの紙も 1 枚目と同じ手つき）
    pub mai: u32,
    pub chigai: f32,
}
impl Touch {
    /// この紙だけの偏り（−1〜1）。1 枚目は 0 で、そこからのばらつきとして数える
    fn kuse(&self, k: u32) -> f32 {
        if self.mai <= 1 { 0.0 } else { self.chigai * (hash(self.mai as i32, k as i32, 500) * 2.0 - 1.0) }
    }
    /// 紙や手つきの模様を、この紙ではどこから取るか（mm）
    fn doko(&self, k: u32) -> (f32, f32) {
        if self.mai <= 1 || self.chigai <= 0.0 { (0.0, 0.0) } else { (hash(self.mai as i32, k as i32, 501) * 900.0, hash(self.mai as i32, k as i32, 502) * 900.0) }
    }
    pub const ON: Touch = Touch { grain: 1.0, baren: 1.0, paper: 1.0, zure: 1.0, mura: 0.0, mai: 1, chigai: 0.0 };
    pub const OFF: Touch = Touch { grain: 0.0, baren: 0.0, paper: 0.0, zure: 0.0, mura: 0.0, mai: 1, chigai: 0.0 };
}

pub struct Recipe {
    pub name: &'static str,
    /// 版ごとの絵具。None の版は摺らない
    pub ink: [Option<Ink>; N],
    pub order: [usize; N],
}

/// 摺る力 1 を 1 として、紙に移る絵具の割合。弱いと移りきらず、強くしても版の上の絵具より増えないので頭打ちになる
pub fn transfer(force: f32) -> f32 {
    if force == 1.0 { 1.0 } else { (1.0 - (-1.2 * force).exp()) / (1.0 - (-1.2f32).exp()) }
}

pub const MARGIN: f32 = 13.0; // mm

pub struct Sheet {
    pub w: usize,
    pub h: usize,
    spec: Vec<Spec>,
    /// 主版の墨が付いている所（0〜1）
    sumi: Vec<f32>,
    /// 墨の線が、後から摺る絵具をはじく強さ（0〜1）。0 だと、下を隠す絵具が線を覆う
    pub hajiki: f32,
    ppm: f32,
    margin: f32,
}

impl Sheet {
    pub fn new(v: &View, t: Touch, margin: f32) -> Sheet {
        let m = (margin * v.ppm) as usize;
        let (w, h) = (v.w + 2 * m, v.h + 2 * m);
        let base = washi();
        let ppm = v.ppm;
        let kami = t.doko(0);
        let spec = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % w) as f32 / ppm + kami.0, (i / w) as f32 / ppm + kami.1);
                let f = 1.0 - t.paper * (0.035 * (1.0 - fiber(x, y)) + 0.03 * (fbm(x * 0.03, y * 0.03, 71, 3) - 0.3));
                base.map(|b| b * f)
            })
            .collect();
        Sheet { w, h, spec, sumi: vec![0.0; w * h], hajiki: 0.0, ppm, margin }
    }

    /// 版 p を、力 force（1 がふつう）で 1 回摺る
    pub fn print(&mut self, v: &View, b: &Block, p: usize, ink: &Ink, force: f32, t: Touch) {
        let (w, ppm) = (self.w, self.ppm);
        let m = (self.margin * ppm) as usize as f32;
        // 版ずれ: 見当に紙を当てるたびの、わずかなずれと回り
        let no = 10 * (p as u32 + 1);
        let j = |k: u32| ((hash(p as i32, k as i32, 91) - 0.5) * 2.0 + 0.8 * t.kuse(no + k)) * t.zure;
        let (dx, dy, rot) = (j(1) * 0.22 * ppm, j(2) * 0.22 * ppm, j(3) * 0.0006);
        let (cx, cy) = (v.w as f32 / 2.0, v.h as f32 / 2.0);
        // 縁だまり: 彫り残した所の縁に絵具が寄る
        let soft = blur(&b.cut, v.w, v.h, 0.35 * ppm);
        let get = |a: &[f32], x: f32, y: f32| -> f32 {
            let (x, y) = (x - 0.5, y - 0.5);
            let (fx, fy) = (x.floor(), y.floor());
            let s = |i: f32, j: f32| if i < 0.0 || j < 0.0 || i >= v.w as f32 || j >= v.h as f32 { 0.0 } else { a[j as usize * v.w + i as usize] };
            lerp(lerp(s(fx, fy), s(fx + 1.0, fy), x - fx), lerp(s(fx, fy + 1.0), s(fx + 1.0, fy + 1.0), x - fx), y - fy)
        };
        let hajiki = self.hajiki;
        // 1 枚ごとの手つき: 刷毛で置く絵具の量、摺る力、ぼかしの幅、ばれんの運び、紙の目
        let line = p == KEY;
        let ryo = 1.0 + if line { 0.06 } else { 0.13 } * t.kuse(no + 4);
        let force = force * (1.0 + if line { 0.08 } else { 0.16 } * t.kuse(no + 5));
        let haba = (0.30 * t.kuse(no + 6)).exp();
        let (te, kami) = (t.doko(no), t.doko(0));
        self.spec.par_iter_mut().zip(self.sumi.par_iter_mut()).enumerate().for_each(|(i, (r, sumi))| {
            let (px, py) = ((i % w) as f32 + 0.5 - m, (i / w) as f32 + 0.5 - m);
            let (ux, uy) = (px - cx, py - cy);
            let (x, y) = (cx + ux - uy * rot + dx, cy + uy + ux * rot + dy);
            let c = get(&b.cut, x, y);
            if c <= 0.001 {
                return;
            }
            let (mx, my) = (px / ppm, py / ppm);
            let mut q = get(&b.ink, x, y);
            if haba != 1.0 && q > 0.0 && q < 1.0 {
                q = q.powf(haba);
            }
            q *= ryo;
            // 木目は版木に付いているので、版と一緒にずれる
            // 力の強弱: 手の届き方で、ゆっくり変わる
            let fc = if t.mura > 0.0 { force * (1.0 + t.mura * 1.5 * (fbm((mx + te.0) * 0.016, (my + te.1) * 0.016, 200 + p as u32, 2) - 0.5)).max(0.0) } else { force };
            q *= transfer(fc);
            let (weak, strong) = ((1.0 - fc).clamp(0.0, 1.0), (fc - 1.0).clamp(0.0, 1.0));
            let g = mokume(x / ppm, y / ppm, p as u32);
            // 弱いと版木の硬い筋だけが当たって木目が立ち、強いと紙が隅まで届いて目立たなくなる
            q *= (1.0 + t.grain * if line { 0.10 } else { 0.42 } * (1.0 + 1.1 * weak - 0.45 * strong) * (g - 0.55)).max(0.0);
            // 強くこすると、ばれんの筋が残る
            q *= 1.0 + t.baren * if line { 0.05 } else { 0.16 } * (1.0 - 0.6 * weak + 1.5 * strong) * (baren(mx + te.0, my + te.1, p as u32) - 0.5);
            let f = fiber(mx + kami.0, my + kami.1);
            q *= 1.0 + t.paper * 0.30 * (f - 0.5);
            // ごま: 紙のくぼみには絵具が届かない。力が弱いほど、紙の山だけに付く
            let goma = smooth(0.18 + 0.36 * weak - 0.15 * strong, 0.42 + 0.36 * weak - 0.15 * strong, noise((mx + kami.0) * 5.5, (my + kami.1) * 5.5, 300 + p as u32) + 0.35 * f);
            q *= lerp(1.0, goma, (t.paper * (0.35 + 0.60 * weak - 0.20 * strong)).min(1.0));
            if !line {
                q *= 1.0 + 0.16 * (1.0 + 1.5 * strong) * t.baren * smooth(0.95, 0.55, get(&soft, x, y));
            }
            let mut q = (q * c).max(0.0);
            if line {
                *sumi = c;
            } else {
                q *= 1.0 - hajiki * *sumi;
            }
            for k in 0..B {
                r[k] = lay(r[k], ink.k[k], ink.s[k], q);
            }
        });
    }

    /// 線形の sRGB
    pub fn linear(&self) -> Vec<[f32; 3]> {
        let t = ToRgb::new();
        self.spec.par_iter().map(|s| t.rgb(s)).collect()
    }

    pub fn rgb8(&self) -> Vec<u8> {
        let t = ToRgb::new();
        self.spec.par_iter().flat_map_iter(|s| t.rgb(s).map(srgb8)).collect()
    }
}

pub fn srgb8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0 + 0.5) as u8
}

/// 木目の筋の、山形の曲がり（mm）。割れも、これに沿って走る
pub fn yamagata(x: f32, p: u32) -> f32 {
    0.00035 * (x - 366.0 * hash(p as i32, 2, 48)).powi(2)
}

/// 版木の木目（0〜1）。年輪の幅は場所で大きく変わり、板目の山形が混じる
pub fn mokume(x: f32, y: f32, p: u32) -> f32 {
    let y = y + 137.0 * p as f32;
    // 山形の中心を絵の外寄りに置き、そこから離れるほど筋が横へ寝る
    let bend = yamagata(x, p);
    let u = (y + bend) * 0.075 + 1.6 * fbm(x * 0.006, y * 0.020, 50 + p, 3) + 0.05 * fbm(x * 0.05, y * 0.3, 60 + p, 2);
    let ring = fbm(0.0, u * 9.0, 40 + p, 3);
    let late = smooth(0.56, 0.70, ring); // 冬目: 硬くて絵具がよく付く細い筋
    let pore = fbm(x * 0.05, (y + bend) * 4.0, 70 + p, 2);
    0.45 * ring + 0.30 * late + 0.25 * pore + 0.12
}

/// ばれんの跡（0〜1）。小さな円を描いて動かした弧の重なり
fn baren(x: f32, y: f32, p: u32) -> f32 {
    const C: f32 = 34.0;
    let (gx, gy) = ((x / C).floor() as i32, (y / C).floor() as i32);
    let (mut s, mut n) = (0.0, 0.0);
    for j in -1..=1 {
        for i in -1..=1 {
            let (ax, ay) = (gx + i, gy + j);
            let c = ((ax as f32 + hash(ax, ay, 80 + p)) * C, (ay as f32 + hash(ax, ay, 90 + p)) * C);
            let d = (x - c.0).hypot(y - c.1);
            let k = smooth(C, C * 0.3, d);
            s += k * (0.5 + 0.5 * (d * 1.9 + 3.0 * noise(x * 0.08, y * 0.08, 95)).sin());
            n += k;
        }
    }
    0.55 * s / f32::max(n, 1e-3) + 0.45 * fbm(x * 0.035, y * 0.035, 97 + p, 3)
}

/// 紙の繊維（0〜1）
fn fiber(x: f32, y: f32) -> f32 {
    let a = fbm(x * 1.1 + 2.0 * noise(x * 0.2, y * 0.2, 101), y * 6.0, 103, 2);
    let b = fbm(x * 5.0, y * 1.3 + 2.0 * noise(x * 0.2, y * 0.2, 102), 104, 2);
    0.5 * a + 0.5 * b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suru(mai: u32, chigai: f32) -> Vec<f32> {
        let v = View::blank(60.0, 40.0, 5.0);
        let n = v.w * v.h;
        let b = Block { cut: vec![1.0; n], ink: (0..n).map(|i| (i / v.w) as f32 / v.h as f32).collect() };
        let t = Touch { mura: 0.3, mai, chigai, ..Touch::ON };
        let mut s = Sheet::new(&v, t, 2.0);
        s.print(&v, &b, USU, &ai(1.0), 1.0, t);
        s.linear().iter().map(|c| c[0]).collect()
    }

    #[test]
    fn every_sheet_differs_a_little_but_the_same_number_is_the_same_sheet() {
        let gap = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32;
        let first = suru(1, 0.0);
        assert_eq!(first, suru(1, 1.0));
        assert_eq!(first, suru(7, 0.0));
        assert_eq!(suru(7, 1.0), suru(7, 1.0));
        for (a, b) in [(1, 2), (2, 3), (7, 8)] {
            let g = gap(&suru(a, 1.0), &suru(b, 1.0));
            assert!(g > 0.002 && g < 0.10, "{a} と {b}: {g}");
        }
    }
}
