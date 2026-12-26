//! 影: 紙に写った点から光の方を見て、間に物があるかを調べる。形だけを求め、濃さは決めない。
//! 点を光の向きに投影して升目に分け、三角形を 1 枚ずつ当てる。影の地図を画素に焼かないので、縁が粗くならない。

use crate::math::*;
use crate::view::View;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// 影が落ちるかを調べる点
pub struct Point {
    pub p: V3,
    /// 自分の面の影を拾わないための、ゆとり
    pub gap: f32,
    /// カメラからの距離
    pub dist: f32,
}

/// 距離の近い点どうしを集めた升目。遠くまで続く地面でも、手前の升目が粗くならない
struct Grid {
    id: Vec<u32>,
    at: Vec<u32>,
    lo: (f32, f32),
    hi: (f32, f32),
    n: usize,
    /// いちばん奥にある点。これより奥の三角形は影を落とさない
    deep: f32,
}

impl Grid {
    fn new(q: &[V3], mut id: Vec<u32>) -> Grid {
        let mn = |f: fn(&V3) -> f32| id.iter().map(|&i| f(&q[i as usize])).fold(f32::MAX, f32::min);
        let mx = |f: fn(&V3) -> f32| id.iter().map(|&i| f(&q[i as usize])).fold(f32::MIN, f32::max);
        let (lo, hi, deep) = ((mn(|q| q.x), mn(|q| q.y)), (mx(|q| q.x), mx(|q| q.y)), mn(|q| q.z));
        let n = ((id.len() as f32 / 3.0).sqrt() as usize).clamp(1, 1024);
        let mut g = Grid { id: vec![], at: vec![0; n * n + 1], lo, hi, n, deep };
        let cell = |i: u32| g.cell(q[i as usize].y, lo.1, hi.1) * n + g.cell(q[i as usize].x, lo.0, hi.0);
        let mut key: Vec<(u32, u32)> = id.par_iter().map(|&i| (cell(i) as u32, i)).collect();
        key.par_sort_unstable();
        id.clear();
        for &(c, i) in &key {
            g.at[c as usize + 1] += 1;
            id.push(i);
        }
        for c in 0..n * n {
            g.at[c + 1] += g.at[c];
        }
        g.id = id;
        g
    }
    fn cell(&self, v: f32, lo: f32, hi: f32) -> usize {
        ((v - lo) / (hi - lo).max(1e-9) * self.n as f32).clamp(0.0, self.n as f32 - 1.0) as usize
    }
}

/// 点ごとに、影の中かどうか。light は光の来る方。tri は t 番の三角形
pub fn cast(pts: &[Point], light: V3, nt: usize, tri: impl Fn(usize) -> [V3; 3] + Sync) -> Vec<bool> {
    // 光に垂直な 2 つの向き。z が大きいほど光に近い
    let u = light.cross(if light.z.abs() < 0.9 { v3(0.0, 0.0, 1.0) } else { v3(1.0, 0.0, 0.0) }).unit();
    let w = light.cross(u);
    let turn = |p: V3| v3(p.dot(u), p.dot(w), p.dot(light));
    let q: Vec<V3> = pts.par_iter().map(|p| turn(p.p)).collect();
    let mut sets: Vec<Vec<u32>> = vec![];
    let first = pts.iter().map(|p| p.dist).fold(f32::MAX, f32::min).max(1e-3);
    for (i, p) in pts.iter().enumerate() {
        let k = ((p.dist / first).log2() / 1.5).clamp(0.0, 9.0) as usize;
        if sets.len() <= k {
            sets.resize(k + 1, vec![]);
        }
        sets[k].push(i as u32);
    }
    let grids: Vec<Grid> = sets.into_iter().filter(|s| !s.is_empty()).map(|s| Grid::new(&q, s)).collect();
    let hit: Vec<AtomicBool> = pts.iter().map(|_| AtomicBool::new(false)).collect();
    (0..nt).into_par_iter().for_each(|t| {
        let a = tri(t).map(turn);
        let area = (a[1].x - a[0].x) * (a[2].y - a[0].y) - (a[1].y - a[0].y) * (a[2].x - a[0].x);
        if !(area.abs() > 1e-14) {
            return;
        }
        let mn = |f: fn(&V3) -> f32| a.iter().map(f).fold(f32::MAX, f32::min);
        let mx = |f: fn(&V3) -> f32| a.iter().map(f).fold(f32::MIN, f32::max);
        let (x0, x1, y0, y1, top) = (mn(|p| p.x), mx(|p| p.x), mn(|p| p.y), mx(|p| p.y), mx(|p| p.z));
        for g in &grids {
            if x1 < g.lo.0 || x0 > g.hi.0 || y1 < g.lo.1 || y0 > g.hi.1 || top < g.deep {
                continue;
            }
            let (cx0, cx1) = (g.cell(x0, g.lo.0, g.hi.0), g.cell(x1, g.lo.0, g.hi.0));
            for cy in g.cell(y0, g.lo.1, g.hi.1)..=g.cell(y1, g.lo.1, g.hi.1) {
                for &i in &g.id[g.at[cy * g.n + cx0] as usize..g.at[cy * g.n + cx1 + 1] as usize] {
                    let p = q[i as usize];
                    if top < p.z || p.x < x0 || p.x > x1 || p.y < y0 || p.y > y1 {
                        continue;
                    }
                    let e = |a: V3, b: V3| ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)) / area;
                    let (c, a_, b) = (e(a[0], a[1]), e(a[1], a[2]), e(a[2], a[0]));
                    if a_ >= 0.0 && b >= 0.0 && c >= 0.0 && a_ * a[0].z + b * a[1].z + c * a[2].z > p.z + pts[i as usize].gap {
                        hit[i as usize].store(true, Relaxed);
                    }
                }
            }
        }
    });
    hit.into_iter().map(|h| h.into_inner()).collect()
}

/// 画素 i に写っている点の、カメラの座標
pub fn point(v: &View, i: usize) -> V3 {
    let (c, y) = (&v.cam, v.dist(i));
    let k = if c.persp { y } else { 1.0 };
    let (px, py) = ((i % v.w) as f32 + 0.5, (i / v.w) as f32 + 0.5);
    v3((px - c.cx) / c.fx * k, y, c.eye - (py - c.cy) / c.fy * k)
}

/// 小さすぎて彫れない島と穴を埋める。min は画素の数
pub fn clean(on: &mut [bool], w: usize, h: usize, min: usize) {
    let mut seen = vec![false; w * h];
    let mut comp = vec![];
    for s in 0..w * h {
        if seen[s] {
            continue;
        }
        comp.clear();
        comp.push(s);
        seen[s] = true;
        let mut k = 0;
        while k < comp.len() {
            let i = comp[k];
            k += 1;
            let (x, y) = (i % w, i / w);
            for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                if ok && !seen[j] && on[j] == on[s] {
                    seen[j] = true;
                    comp.push(j);
                }
            }
        }
        if comp.len() < min {
            let v = !on[s];
            comp.iter().for_each(|&i| on[i] = v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plate_shades_only_the_ground_below_it() {
        let g = |x: f32, y: f32| Point { p: v3(x, y, 0.0), gap: 0.01, dist: y };
        // 高さ 2 m の板。光は斜め 45 度の右から来るので、影は左へ 2 m ずれる
        let tri = |t: usize| {
            let c = [v3(-1.0, 4.0, 2.0), v3(1.0, 4.0, 2.0), v3(1.0, 6.0, 2.0), v3(-1.0, 6.0, 2.0)];
            [[c[0], c[1], c[2]], [c[0], c[2], c[3]], [v3(-9.0, 1.0, 0.0), v3(9.0, 1.0, 0.0), v3(0.0, 900.0, 0.0)]][t]
        };
        let pts = [g(-2.0, 5.0), g(0.0, 5.0), g(-2.0, 7.0), g(-2.0, 400.0)];
        // 地面そのもの（3 枚目）は、地面に影を落とさない
        assert_eq!(cast(&pts, v3(1.0, 0.0, 1.0).unit(), 3, tri), [true, false, false, false]);
    }
}
