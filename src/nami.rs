//! 波: 水面の高さから、版に彫る線を決める。線は場面の中の場所に付くので、視点を動かしても水の上に留まる。
//! 高さだけで決めると地図の等高線のようになるので、ゆるいむらを足し、線を太らせ、細らせ、切る。

use crate::carve::{blur, engrave};
use crate::math::*;
use crate::view::View;
use rayon::prelude::*;
use std::collections::HashMap;

/// 素材の設定
#[derive(Clone, Copy)]
pub struct Set {
    /// 線 1 本ごとの高さの差（m）。0 なら、波の高さから決める
    pub kan: f32,
    /// 線の太さの倍率
    pub futosa: f32,
    /// 濃い藍にする谷と、紙の白で残す頂の広さ（波の高さに対する割合）
    pub tani: f32,
    pub itadaki: f32,
}

pub struct Nami {
    pub set: Set,
    step: f32,
    /// 波のおよその長さ（m）
    len: f32,
    /// 波の高さの真ん中と、谷から山まで
    mid: f32,
    h: f32,
    /// 水面が平らなほど 1。高さで線が決まらないので、むらを強めて、ゆるい筋にする
    pub nagi: f32,
    /// 手前の水までの距離
    near: f32,
    /// 視点の場所と、見る向き（場面の座標）。平行投影では、どこも同じ向きに見る
    me: Option<V3>,
    muku: V3,
}

/// 線。進む向きの左が、高い側
pub struct Sen {
    pub p: Vec<(f32, f32)>,
    /// 太さ（画素）
    pub wd: Vec<f32>,
}

/// 自動のときに、谷から山までに彫る線の数
const HON: f32 = 14.0;
/// 線に沿って紙の白で残す帯の、線に対する太さ
const SHIROI: f32 = 0.8;

impl Nami {
    /// z は水面の高さ、d は写っている水までの距離、haba は手前で写っている幅のおよそ（m）
    pub fn new(set: Set, mut z: Vec<f32>, mut d: Vec<f32>, haba: f32, me: Option<V3>, muku: V3) -> Option<Nami> {
        z.retain(|z| z.is_finite());
        if z.is_empty() || d.is_empty() {
            return None;
        }
        z.sort_by(f32::total_cmp);
        d.sort_by(f32::total_cmp);
        let at = |a: &[f32], t: f32| a[((a.len() - 1) as f32 * t) as usize];
        let (lo, hi) = (at(&z, 0.03), at(&z, 0.97));
        // 間隔を手で決めたときは、視点にも波の高さにもよらず、線が同じ場所に付く
        let (step, len, h) = if set.kan > 0.0 {
            (set.kan, set.kan * HON * 5.0, (hi - lo).max(set.kan * HON * 0.5))
        } else {
            let h = (hi - lo).max(haba * 0.02).max(1e-6);
            (h / HON, h * 5.0, h)
        };
        // 凪いだ水面では、写っている広さに合わせた、長い筋にする
        let nagi = 1.0 - ((hi - lo) / h).clamp(0.0, 1.0);
        let len = if set.kan > 0.0 { len } else { len.max(haba * 0.6 * nagi) };
        Some(Nami { set, step, len, mid: (lo + hi) * 0.5, h, nagi, near: at(&d, 0.15), me, muku })
    }
    /// 場面の中の場所 → 段。整数になる所に線を彫る
    pub fn dan(&self, p: V3) -> f32 {
        let (x, y) = (p.x / self.len, p.y / self.len);
        // 間隔を手で決めたときは変えない。波の高さはコマごとに変わるので、線がずれる
        let k = if self.set.kan > 0.0 { 1.0 } else { 1.0 + 2.0 * self.nagi };
        p.z / self.step + 1.7 * k * (noise(x * 0.8, y * 1.3, 501) - 0.5) + 0.5 * k * (noise(x * 2.9, y * 4.1, 502) - 0.5)
    }
    /// 波の谷 0 から山 1 と、それをどれだけ明るさに効かせるか
    pub fn takasa(&self, p: V3) -> (f32, f32) {
        (((p.z - self.mid) / self.h + 0.5).clamp(0.0, 1.0), 0.65 * (1.0 - self.nagi))
    }
    /// 谷 0 から山 1 を、線の流れに沿った縁で分けたもの
    fn sou(&self, p: V3) -> f32 {
        (self.dan(p) + 0.9 * (noise(p.x / self.len * 1.3, p.y / self.len * 2.3, 505) - 0.5) - self.mid / self.step) * self.step / self.h * (1.0 - self.nagi) + 0.5
    }
    /// 段の線に沿う向き。n は面の向き
    pub fn muki(&self, p: V3, n: V3) -> V3 {
        let e = self.len * 0.01;
        let g = |d: V3| self.dan(p + d * e) - self.dan(p - d * e);
        v3(g(v3(1.0, 0.0, 0.0)), g(v3(0.0, 1.0, 0.0)), g(v3(0.0, 0.0, 1.0))).cross(n)
    }

    /// 写っている水面の線。pos は画素の場面の中の場所（水でなければ None）
    pub fn sen(&self, v: &View, pos: impl Fn(usize) -> Option<V3> + Sync) -> Vec<Sen> {
        let s = ((0.22 * v.ppm) as usize).max(1);
        let (gw, gh) = ((v.w - 1) / s + 1, (v.h - 1) / s + 1);
        let at = |g: usize| (g / gw) * s * v.w + (g % gw) * s;
        let ten: Vec<Option<(V3, f32)>> = (0..gw * gh).into_par_iter().map(|g| pos(at(g)).map(|p| (p, self.dan(p)))).collect();
        // 升目の辺 → 線が横切る場所。向きをそろえた短い線を、あとでつなぐ
        type Key = (u32, i32);
        let mut next: HashMap<Key, Key> = HashMap::new();
        let mut place: HashMap<Key, ((f32, f32), V3, f32)> = HashMap::new();
        for y in 0..gh - 1 {
            for x in 0..gw - 1 {
                let g = y * gw + x;
                let c = [g, g + 1, g + gw + 1, g + gw];
                let Some(t) = c.iter().map(|&g| ten[g]).collect::<Option<Vec<_>>>() else { continue };
                let inv = c.map(|g| v.inv[at(g)]);
                let (a, b) = inv.iter().fold((f32::MAX, 0.0f32), |s, &i| (s.0.min(i), s.1.max(i)));
                if v.cam.persp && b > a * 1.15 {
                    continue;
                }
                // 奥ほど、2 本に 1 本ずつ間引く
                let k = if v.cam.persp { (v.dist(at(g)) / self.near).log2().max(0.0) } else { 0.0 };
                let every = 1i32 << (k as u32).min(12);
                let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |s, t| (s.0.min(t.1), s.1.max(t.1)));
                let mut n = (lo / every as f32).ceil() as i32 * every;
                while (n as f32) < hi {
                    let nf = n as f32;
                    let id = [g as u32 * 2, (g + 1) as u32 * 2 + 1, (g + gw) as u32 * 2, g as u32 * 2 + 1];
                    // 時計回りに見て、低い所から高い所へ移る辺が終わり、逆が始まり
                    let (mut from, mut to) = (vec![], vec![]);
                    for e in 0..4 {
                        let (i, j) = (e, (e + 1) % 4);
                        let (a, b) = (t[i].1 >= nf, t[j].1 >= nf);
                        if a == b {
                            continue;
                        }
                        let u = (nf - t[i].1) / (t[j].1 - t[i].1);
                        let q = |g: usize| ((g % gw * s) as f32, (g / gw * s) as f32);
                        let (qa, qb) = (q(c[i]), q(c[j]));
                        let kk = if n % (every * 2) == 0 { 1.0 } else { 1.0 - smooth(0.25, 0.95, k.fract()) };
                        place.insert((id[e], n), ((lerp(qa.0, qb.0, u), lerp(qa.1, qb.1, u)), t[i].0 + (t[j].0 - t[i].0) * u, kk));
                        if a { from.push(id[e]) } else { to.push(id[e]) }
                    }
                    for (a, b) in to.iter().zip(&from) {
                        next.insert((*a, n), (*b, n));
                    }
                    n += every;
                }
            }
        }
        let has: std::collections::HashSet<Key> = next.values().copied().collect();
        let mut keys: Vec<Key> = next.keys().copied().collect();
        // 端のある線を先に。輪は残りから
        keys.sort_by_key(|k| (has.contains(k), k.1, k.0));
        let mut out = vec![];
        for k in keys {
            let mut ps = vec![];
            let mut c = k;
            while let Some(n) = next.remove(&c) {
                ps.push(place[&c]);
                c = n;
            }
            if ps.len() < 8 {
                continue;
            }
            ps.push(place[&c]);
            self.kiru(v, &ps, &mut out);
        }
        out
    }

    /// 1 本の線に抑揚を付け、細くなった所で切る
    fn kiru(&self, v: &View, ps: &[((f32, f32), V3, f32)], out: &mut Vec<Sen>) {
        let n = ps.len();
        let r = 4usize;
        let q: Vec<(f32, f32)> = (0..n)
            .map(|i| {
                let m = r.min(i).min(n - 1 - i);
                let (a, b) = ps[i - m..=i + m].iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 .0, s.1 + p.0 .1));
                (a / (2 * m + 1) as f32, b / (2 * m + 1) as f32)
            })
            .collect();
        // 急に曲がる所を調べる幅
        let m = ((1.6 * v.ppm) as usize).max(2);
        let wd: Vec<f32> = (0..n)
            .map(|i| {
                let (p, kk) = (ps[i].1, ps[i].2);
                let (a, b) = (q[i.saturating_sub(6)], q[(i + 6).min(n - 1)]);
                let l = (b.0 - a.0).hypot(b.1 - a.1).max(1e-6);
                // 紙の上で横に流れる所を太く、縦に立つ所を細く。輪は両端で切れて、波の筋になる
                let yoko = lerp(0.25 * (1.0 - self.nagi), 1.0, smooth(0.15, 0.75, (b.0 - a.0).abs() / l));
                // 真上から見た水面では、縦も横もない
                let sita = self.me.map_or(self.muku, |o| (p - o).unit()).z.abs();
                let yoko = lerp(yoko, 1.0, smooth(0.5, 0.9, sita));
                // 小さく折れ返る所は、刀が回らない
                let (a, b) = (q[i.saturating_sub(m)], q[(i + m).min(n - 1)]);
                let (d0, d1) = ((q[i].0 - a.0, q[i].1 - a.1), (b.0 - q[i].0, b.1 - q[i].1));
                let magari = (d0.0 * d1.0 + d0.1 * d1.1) / (d0.0.hypot(d0.1) * d1.0.hypot(d1.1)).max(1e-6);
                let yoko = yoko * if i < m || i + m >= n { 1.0 } else { smooth(0.1, 0.75, magari) };
                let j = (q[i].1 as usize).min(v.h - 1) * v.w + (q[i].0 as usize).min(v.w - 1);
                let d = if v.cam.persp { (self.near / v.dist(j).max(1e-6)).powf(0.55).clamp(0.22, 1.5) } else { 1.0 };
                let (x, y) = (p.x / self.len, p.y / self.len);
                // 真上から見ると輪が閉じて地図のように見えるので、切れ目を増やす
                let kire = lerp(-0.85, -1.5, smooth(0.5, 0.9, sita));
                let mura = noise(x * 1.1 + 7.0, y * 1.9, 503) * 0.7 + noise(x * 3.1, y * 4.7, 504) * 0.3;
                1.05 * self.set.futosa * v.ppm * d * yoko * kk * lerp(kire, 2.7, mura).max(0.0)
            })
            .collect();
        // 折れ返りの近くで太さが細かく変わると縁がぎざつくので、ならす
        let r = ((0.5 * v.ppm) as usize).max(1);
        let wd: Vec<f32> = (0..n)
            .map(|i| {
                let a = &wd[i.saturating_sub(r)..(i + r + 1).min(n)];
                a.iter().sum::<f32>() / a.len() as f32
            })
            .collect();
        let min = 0.07 * v.ppm;
        let mut i = 0;
        while i < n {
            let j = (i..n).find(|&j| wd[j] < min).unwrap_or(n);
            let long: f32 = q[i..j].windows(2).map(|a| (a[1].0 - a[0].0).hypot(a[1].1 - a[0].1)).sum();
            if j - i > 3 && long > 3.5 * v.ppm {
                // 彫刻刀の線: 入りと抜きが細い
                let mut s = 0.0;
                let w = (i..j)
                    .map(|k| {
                        if k > i {
                            s += (q[k].0 - q[k - 1].0).hypot(q[k].1 - q[k - 1].1);
                        }
                        wd[k] * smooth(-0.1 * v.ppm, 4.0 * v.ppm, s.min(long - s))
                    })
                    .collect();
                out.push(Sen { p: q[i..j].to_vec(), wd: w });
            }
            i = j.max(i) + 1;
        }
    }
}

/// 版に彫る所。どれも 0〜1 の画素
pub struct Ban {
    /// 線（絵具を付ける）
    pub sen: Vec<f32>,
    /// 線の高い側の帯と、波の頂（紙の白で残す）
    pub shiroi: Vec<f32>,
    /// 谷の面（濃い藍）
    pub tani: Vec<f32>,
}

impl Nami {
    /// men が偽なら、谷と頂の面を作らず、線と帯だけにする
    pub fn horu(&self, v: &View, pos: impl Fn(usize) -> Option<V3> + Sync, men: bool) -> Ban {
        let (w, h) = (v.w, v.h);
        let (mut sen, mut obi) = (vec![0.0f32; w * h], vec![0.0f32; w * h]);
        if self.set.futosa > 0.0 {
            for s in self.sen(v, &pos) {
                engrave(&mut sen, w, h, &s.p, &s.wd);
                let s = shiroi(&s, v.ppm);
                engrave(&mut obi, w, h, &s.p, &s.wd);
            }
        }
        let mut tani = vec![];
        if men {
            let sou: Vec<f32> = (0..w * h).into_par_iter().map(|i| pos(i).map_or(0.5, |p| self.sou(p))).collect();
            // 0 と 1 では、面をまったく作らないか、すっかり覆う
            let of = |f: &(dyn Fn(f32) -> bool + Sync)| -> Vec<f32> {
                let a: Vec<f32> = sou.par_iter().map(|&s| f(s) as u8 as f32).collect();
                blur(&a, w, h, 0.2 * v.ppm).iter().map(|&b| smooth(0.36, 0.64, b)).collect()
            };
            let (t, i) = (self.set.tani, self.set.itadaki);
            tani = of(&|s| t > 0.0 && s < t);
            let itadaki = of(&|s| i > 0.0 && s > 1.0 - i);
            obi.iter_mut().zip(&itadaki).for_each(|(o, &i)| *o = o.max(i));
        }
        // 水の外へはみ出した分は彫らない
        for i in (0..w * h).filter(|&i| pos(i).is_none()) {
            (sen[i], obi[i]) = (0.0, 0.0);
            if men {
                tani[i] = 0.0;
            }
        }
        Ban { sen, shiroi: obi, tani }
    }
}

/// 線の高い側に沿う、紙の白で残す帯
fn shiroi(s: &Sen, ppm: f32) -> Sen {
    let n = s.p.len();
    let p = (0..n)
        .map(|i| {
            let (a, b) = (s.p[i.saturating_sub(2)], s.p[(i + 2).min(n - 1)]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let l = dx.hypot(dy).max(1e-6);
            let k = s.wd[i] * (0.5 + SHIROI * 0.5);
            (s.p[i].0 + dy / l * k, s.p[i].1 - dx / l * k)
        })
        .collect();
    Sen { p, wd: s.wd.iter().map(|w| (w * SHIROI - 0.05 * ppm).max(0.0)).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SET: Set = Set { kan: 0.1, futosa: 1.0, tani: 0.3, itadaki: 0.1 };

    /// 奥へ行くほど高くなる斜面を、斜め上から見る
    fn saka(set: Set, dx: f32) -> (View, Vec<V3>, Nami) {
        let mut v = View::blank(80.0, 60.0, 4.0);
        let (w, h) = (v.w, v.h);
        v.cam = crate::view::Cam { cx: w as f32 / 2.0 - dx * 40.0, cy: h as f32 / 2.0, fx: 40.0, fy: 40.0, eye: 0.0, persp: false, near: 0.0, far: 100.0 };
        let p: Vec<V3> = (0..w * h)
            .map(|i| {
                let (x, y) = (((i % w) as f32 - v.cam.cx) / 40.0, (h as f32 / 2.0 - (i / w) as f32) / 40.0);
                v3(x, y, y * 0.5)
            })
            .collect();
        let n = Nami::new(set, p.iter().map(|p| p.z).collect(), vec![1.0; 10], 8.0, None, v3(0.0, 0.8, -0.6)).unwrap();
        (v, p, n)
    }

    #[test]
    fn lines_run_across_the_slope_with_the_high_side_on_the_left() {
        let (v, p, n) = saka(SET, 0.0);
        let l = n.sen(&v, |i| Some(p[i]));
        assert!(l.len() > 8, "{}", l.len());
        let (mut yoko, mut tate) = (0.0, 0.0);
        for s in &l {
            for k in s.p.windows(2) {
                yoko += (k[1].0 - k[0].0).abs();
                tate += (k[1].1 - k[0].1).abs();
            }
            // 上が高いので、右へ進む
            assert!(s.p[s.p.len() - 1].0 > s.p[0].0);
            assert!(s.wd.iter().all(|w| w.is_finite() && *w >= 0.0));
        }
        assert!(yoko > 2.0 * tate, "{yoko} {tate}");
    }

    #[test]
    fn a_fixed_step_keeps_the_lines_on_the_water() {
        // 高さの基準が変わっても、同じ場所の段は同じ
        let (_, _, a) = saka(SET, 0.0);
        let b = Nami::new(SET, vec![0.0, 0.5, 3.0], vec![7.0], 20.0, None, v3(0.0, 1.0, 0.0)).unwrap();
        for k in 0..20 {
            let p = v3(k as f32 * 0.7, k as f32 * -0.3, 0.1 * k as f32);
            assert_eq!(a.dan(p), b.dan(p));
        }
    }

    #[test]
    fn flat_or_missing_water_is_safe() {
        assert!(Nami::new(SET, vec![], vec![1.0], 1.0, None, v3(0.0, 1.0, 0.0)).is_none());
        assert!(Nami::new(SET, vec![1.0], vec![], 1.0, None, v3(0.0, 1.0, 0.0)).is_none());
        let n = Nami::new(Set { kan: 0.0, ..SET }, vec![2.0; 50], vec![3.0; 50], 4.0, None, v3(0.0, 1.0, 0.0)).unwrap();
        assert!(n.nagi > 0.99);
        let p = v3(1.0, 2.0, 2.0);
        assert!(n.dan(p).is_finite() && (n.sou(p) - 0.5).abs() < 1e-3);
        // 平らな水面は、谷にも頂にもしない
        assert_eq!(n.takasa(p).1, 0.0);
    }

    #[test]
    fn only_the_water_is_carved() {
        let (v, p, n) = saka(SET, 0.0);
        let b = n.horu(&v, |i| (i % v.w < 100).then(|| p[i]), true);
        assert!(b.sen.iter().any(|&s| s > 0.9) && b.tani.iter().any(|&s| s > 0.9));
        for i in (0..v.w * v.h).filter(|i| i % v.w >= 100) {
            assert_eq!((b.sen[i], b.shiroi[i], b.tani[i]), (0.0, 0.0, 0.0));
        }
    }
}
