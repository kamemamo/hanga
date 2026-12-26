//! 見る: 場面を紙の上に投影し、画素ごとに「どの面か」と「どれだけ遠いか」だけを求める。光も色も計算しない。

use crate::math::*;
use crate::scene::*;

pub struct View {
    pub w: usize,
    pub h: usize,
    /// 1 mm あたりの画素
    pub ppm: f32,
    /// 地平線の高さ（絵の上の端からの mm）
    pub horizon: f32,
    pub label: Vec<u32>,
    /// 距離の逆数（平行投影では、far − 距離）。どちらも画面の上で線形で、大きいほど近い
    pub inv: Vec<f32>,
    pub cam: Cam,
}

/// カメラ。座標は x が右、y が奥、z が上
#[derive(Clone, Copy)]
pub struct Cam {
    /// 画面の中心（画素）と、焦点距離（画素。平行投影では 1 m あたりの画素）
    pub cx: f32,
    pub cy: f32,
    pub fx: f32,
    pub fy: f32,
    pub eye: f32,
    pub persp: bool,
    pub near: f32,
    pub far: f32,
}

impl View {
    /// 3D の点 → 画素の座標と、距離の逆数
    pub fn project(&self, p: V3) -> (f32, f32, f32) {
        let c = &self.cam;
        let (inv, k) = if c.persp { (1.0 / p.y, 1.0 / p.y) } else { (c.far - p.y, 1.0) };
        (c.cx + c.fx * p.x * k, c.cy - c.fy * (p.z - c.eye) * k, inv)
    }
    /// 画素の物までの距離
    pub fn dist(&self, i: usize) -> f32 {
        if self.cam.persp { 1.0 / self.inv[i].max(1e-6) } else { self.cam.far - self.inv[i] }
    }

    /// 何も写っていない画面
    pub fn blank(wmm: f32, hmm: f32, ppm: f32) -> View {
        let (w, h) = ((wmm * ppm) as usize, (hmm * ppm) as usize);
        let cam = Cam { cx: 0.0, cy: 0.0, fx: 1.0, fy: 1.0, eye: 0.0, persp: true, near: 1.0, far: 0.0 };
        View { w, h, ppm, horizon: hmm, label: vec![L_SKY; w * h], inv: vec![0.0; w * h], cam }
    }

    pub fn new(sc: &Scene, wmm: f32, hmm: f32, ppm: f32) -> View {
        let (w, h) = ((wmm * ppm) as usize, (hmm * ppm) as usize);
        let mut v = View { w, h, ppm, horizon: hmm * 0.47, label: vec![L_SKY; w * h], inv: vec![0.0; w * h], cam: Cam {
            cx: w as f32 / 2.0,
            cy: hmm * 0.47 * ppm,
            fx: FOCAL * ppm,
            fy: FOCAL * ppm,
            eye: EYE,
            persp: true,
            near: 1.0,
            far: 0.0,
        } };
        let sun = (wmm * 0.235, v.horizon - 33.0, 11.5f32);
        for y in 0..h {
            let my = (y as f32 + 0.5) / ppm;
            for x in 0..w {
                let mx = (x as f32 + 0.5) / ppm;
                let i = y * w + x;
                if my > v.horizon {
                    v.label[i] = L_WATER;
                    v.inv[i] = (my - v.horizon) / (FOCAL * EYE);
                } else if (mx - sun.0).hypot(my - sun.1) < sun.2 {
                    v.label[i] = L_SUN;
                }
            }
        }
        for t in &sc.tris {
            if t.p.iter().any(|p| p.y < 1.0) {
                continue;
            }
            let q = t.p.map(|p| v.project(p));
            let label = &mut v.label;
            fill(q, w, 0, &mut v.inv, |i, _| label[i] = t.label);
        }
        v
    }

    /// 彫れないほど小さい面（mm² で min より狭い）を、いちばん長く接している隣の面にまとめる
    pub fn merge_small(&mut self, min: f32) -> usize {
        let (w, h) = (self.w, self.h);
        let min_px = (min * self.ppm * self.ppm) as usize;
        let mut seen = vec![false; w * h];
        let mut merged = 0;
        let mut comp = vec![];
        for s in 0..w * h {
            if seen[s] {
                continue;
            }
            let l = self.label[s];
            comp.clear();
            comp.push(s);
            seen[s] = true;
            let mut near: Vec<(u32, u32)> = vec![];
            let mut k = 0;
            while k < comp.len() {
                let i = comp[k];
                k += 1;
                let (x, y) = (i % w, i / w);
                for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                    if !ok {
                        continue;
                    }
                    if self.label[j] != l {
                        match near.iter_mut().find(|n| n.0 == self.label[j]) {
                            Some(n) => n.1 += 1,
                            None => near.push((self.label[j], 1)),
                        }
                    } else if !seen[j] {
                        seen[j] = true;
                        comp.push(j);
                    }
                }
            }
            if comp.len() < min_px {
                if let Some(n) = near.iter().max_by_key(|n| n.1) {
                    for &i in &comp {
                        self.label[i] = n.0;
                    }
                    merged += 1;
                }
            }
        }
        merged
    }
}

/// 三角形 1 枚を塗る。inv は、画面の上から y_top 行目に始まる帯。手前になった画素ごとに put（帯の中の画素、重心座標）を呼ぶ
pub fn fill(q: [(f32, f32, f32); 3], w: usize, y_top: usize, inv: &mut [f32], mut put: impl FnMut(usize, [f32; 3])) {
    let area = (q[1].0 - q[0].0) * (q[2].1 - q[0].1) - (q[1].1 - q[0].1) * (q[2].0 - q[0].0);
    if !(area.abs() >= 1e-9) {
        return;
    }
    let y_end = y_top + inv.len() / w;
    let mn = |f: fn(&(f32, f32, f32)) -> f32| q.iter().map(f).fold(f32::MAX, f32::min);
    let mx = |f: fn(&(f32, f32, f32)) -> f32| q.iter().map(f).fold(f32::MIN, f32::max);
    let (y0, y1) = ((mn(|q| q.1) - 0.5).ceil().max(y_top as f32) as usize, (mx(|q| q.1) - 0.5).floor().min(y_end as f32 - 1.0));
    if y1 < y0 as f32 {
        return;
    }
    let (x0, x1) = ((mn(|q| q.0) - 0.5).ceil().max(0.0) as usize, (mx(|q| q.0) - 0.5).floor().min(w as f32 - 1.0));
    if x1 < x0 as f32 {
        return;
    }
    for y in y0..=y1 as usize {
        for x in x0..=x1 as usize {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let e = |a: usize, b: usize| ((q[b].0 - q[a].0) * (py - q[a].1) - (q[b].1 - q[a].1) * (px - q[a].0)) / area;
            let (c, a, b) = (e(0, 1), e(1, 2), e(2, 0));
            if a < -1e-5 || b < -1e-5 || c < -1e-5 {
                continue;
            }
            let near = a * q[0].2 + b * q[1].2 + c * q[2].2;
            let i = (y - y_top) * w + x;
            // 同じ平面に重なった物は、いつも先に塗った方を残す（計算の誤差でまだらにしない）
            if near > inv[i] + inv[i].abs() * 3e-6 {
                inv[i] = near;
                put(i, [a, b, c]);
            }
        }
    }
}
