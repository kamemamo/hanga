//! 彫り線: 面の丸みに沿って流れる墨の線。
//! 向きは画面の模様ではなく、3D の面の向きと、物の軸から決める。間隔は紙の上の mm で決める。

use crate::math::*;
use rayon::prelude::*;

/// 画素ごとの線の向き。線を彫らない所は None
#[derive(Clone, Copy)]
pub struct Nagare {
    /// 画面の上の向き（長さ 1）
    pub d: (f32, f32),
    /// 線をまたがせない区切り（物と面の番号）
    pub part: u32,
    /// 明るさ 0〜1。明るい所は線をまばらにする
    pub light: f32,
    /// 正面を向いているほど 1、縁では 0。縁に近いほど線が詰まる
    pub face: f32,
    /// 線の太さの倍率
    pub w: f32,
}

/// 物の軸。細長い物は長い方の向き、そうでなければ上
pub fn axis(p: impl Iterator<Item = V3> + Clone, up: V3) -> V3 {
    let (mut n, mut c) = (0.0f64, [0.0f64; 3]);
    for v in p.clone() {
        n += 1.0;
        for (c, v) in c.iter_mut().zip([v.x, v.y, v.z]) {
            *c += v as f64;
        }
    }
    let c = c.map(|c| c / n.max(1.0));
    let mut m = [[0.0f64; 3]; 3];
    for v in p {
        let d = [v.x as f64 - c[0], v.y as f64 - c[1], v.z as f64 - c[2]];
        for a in 0..3 {
            for b in 0..3 {
                m[a][b] += d[a] * d[b];
            }
        }
    }
    let mul = |v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|a| (0..3).map(|b| m[a][b] * v[b]).sum()) };
    let len = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    // いちばん伸びた向きを、掛け算の繰り返しで求める
    let mut v = [0.36f64, 0.48, 0.8];
    for _ in 0..60 {
        let q = mul(v);
        let l = len(q);
        if l < 1e-30 {
            return up;
        }
        v = q.map(|x| x / l);
    }
    let (long, all) = (len(mul(v)), m[0][0] + m[1][1] + m[2][2]);
    // 残りの 2 つの向きの、広がりの 2 乗の平均と比べる
    if long < 5.0 * (all - long).max(1e-30) / 2.0 {
        return up;
    }
    let a = v3(v[0] as f32, v[1] as f32, v[2] as f32);
    if a.dot(up) < 0.0 { -a } else { a }
}

pub type Line = (Vec<(f32, f32)>, Vec<f32>);

/// 流れに沿って、ほぼ同じ間隔の線を引く。gap は間隔（mm）、width は太さ（mm）
pub fn lines(f: &[Option<Nagare>], w: usize, h: usize, ppm: f32, gap: f32, width: f32) -> Vec<Line> {
    let at = |x: f32, y: f32| if x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32 { f[y as usize * w + x as usize] } else { None };
    let room = |n: &Nagare| gap * ppm * (0.9 + 0.95 * smooth(0.15, 0.85, n.light)) * lerp(0.5, 1.0, smooth(0.0, 0.7, n.face));
    // 引いた線の点を升目に入れて、近すぎないかを調べる
    let cell = gap * ppm * 2.0;
    let (gw, gh) = ((w as f32 / cell) as usize + 1, (h as f32 / cell) as usize + 1);
    let mut drawn: Vec<Vec<(f32, f32, u32)>> = vec![vec![]; gw * gh];
    let clear = |drawn: &[Vec<(f32, f32, u32)>], x: f32, y: f32, part: u32, r: f32| {
        let (cx, cy) = ((x / cell) as usize, (y / cell) as usize);
        (cy.saturating_sub(1)..(cy + 2).min(gh)).all(|b| {
            (cx.saturating_sub(1)..(cx + 2).min(gw))
                .all(|a| drawn[b * gw + a].iter().all(|q| q.2 != part || (q.0 - x).powi(2) + (q.1 - y).powi(2) >= r * r))
        })
    };
    // 始める所は、紙の上の mm で決めた升目から、でたらめな順に選ぶ。絵の細かさを変えても同じ所から始まる
    let s = gap * 0.6;
    let (sw, sh) = ((w as f32 / ppm / s) as i32 + 1, (h as f32 / ppm / s) as i32 + 1);
    let mut seeds: Vec<(f32, i32, i32)> = (0..sw * sh)
        .into_par_iter()
        .map(|k| (hash(k % sw, k / sw, 61), k % sw, k / sw))
        .filter(|&(_, i, j)| at((i as f32 + 0.5) * s * ppm, (j as f32 + 0.5) * s * ppm).is_some())
        .collect();
    seeds.par_sort_by(|a, b| a.partial_cmp(b).unwrap());
    let step = 0.3 * ppm;
    let mut out = vec![];
    for (no, i, j) in seeds {
        let q = ((i as f32 + hash(i, j, 62)) * s * ppm, (j as f32 + hash(i, j, 63)) * s * ppm);
        let Some(n) = at(q.0, q.1) else { continue };
        // 線は群れて、間を空ける。光の当たる所ほど、何も彫らない所が広い
        let herd = fbm(q.0 / ppm * 0.075, q.1 / ppm * 0.075, 69, 2);
        if herd < 0.22 + 0.34 * smooth(0.1, 0.8, n.light) * smooth(0.2, 0.7, n.face) + 0.5 * smooth(0.6, 0.2, n.w) {
            continue;
        }
        if !clear(&drawn, q.0, q.1, n.part, room(&n)) {
            continue;
        }
        // 明るい所の線は短い
        let long = lerp(8.0, 50.0, hash(i, j, 64).powi(2)) * lerp(1.0, 0.55, n.light) * ppm;
        let run = |sign: f32, long: f32| {
            let (mut p, mut d, mut a) = (q, (n.d.0 * sign, n.d.1 * sign), vec![]);
            while (a.len() as f32) * step < long {
                let Some(m) = at(p.0 + d.0 * step * 0.5, p.1 + d.1 * step * 0.5).filter(|m| m.part == n.part) else { break };
                let k = if m.d.0 * d.0 + m.d.1 * d.1 < 0.0 { -1.0 } else { 1.0 };
                let e = (m.d.0 * k, m.d.1 * k);
                // 急に曲がる所と、ほかの線に寄りすぎた所で止める
                if e.0 * d.0 + e.1 * d.1 < 0.86 {
                    break;
                }
                let r = (p.0 + e.0 * step, p.1 + e.1 * step);
                let Some(t) = at(r.0, r.1).filter(|t| t.part == n.part) else { break };
                if !clear(&drawn, r.0, r.1, n.part, room(&t) * 0.55) {
                    break;
                }
                a.push(r);
                (p, d) = (r, e);
            }
            a
        };
        let part = lerp(0.3, 0.7, hash(i, j, 65));
        let mut line: Vec<(f32, f32)> = run(-1.0, long * part).into_iter().rev().collect();
        line.push(q);
        line.extend(run(1.0, long * (1.0 - part)));
        let len = line.len();
        if (len as f32) * step < 2.5 * ppm {
            continue;
        }
        for p in &line {
            drawn[(p.1 / cell) as usize * gw + (p.0 / cell) as usize].push((p.0, p.1, n.part));
        }
        let id = (no * 1e6) as i32;
        let wd: Vec<f32> = (0..len)
            .map(|k| {
                let t = k as f32 / (len - 1) as f32;
                let m = at(line[k].0, line[k].1).map_or(0.0, |m| m.w * lerp(1.15, 0.75, m.light));
                // 入りは早く太り、長く抜く
                width * ppm * m * (smooth(-0.04, 0.16, t) * smooth(1.04, 0.45, t)).sqrt() * (0.85 + 0.3 * noise(t * 6.0, id as f32, 66)) * lerp(0.7, 1.25, hash(i, j, 70))
            })
            .collect();
        // 手のゆれ
        let line = line
            .iter()
            .enumerate()
            .map(|(k, p)| {
                let u = k as f32 * step / ppm;
                (p.0 + (noise(u * 0.22, id as f32, 67) - 0.5) * 0.35 * ppm, p.1 + (noise(u * 0.22, id as f32, 68) - 0.5) * 0.35 * ppm)
            })
            .collect();
        out.push((line, wd));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_follows_a_leaning_pole_but_not_a_ball() {
        let up = v3(0.0, 0.0, 1.0);
        let lean = v3(0.6, 0.0, 0.8);
        let pole: Vec<V3> = (0..80).map(|i| lean * (i as f32 * 0.1) + v3((i % 2) as f32 * 0.2, (i / 2 % 2) as f32 * 0.2, 0.0)).collect();
        assert!(axis(pole.iter().copied(), up).dot(lean) > 0.99);
        let cube: Vec<V3> = (0..8).map(|i| v3((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32)).collect();
        assert_eq!(axis(cube.iter().copied(), up), up);
    }

    #[test]
    fn lines_follow_the_flow_and_keep_apart() {
        let (w, h, ppm) = (240, 240, 4.0);
        let d = (0.6f32, 0.8f32);
        let f: Vec<Option<Nagare>> =
            (0..w * h).map(|i| (i % w > 20).then_some(Nagare { d, part: 1, light: 0.0, face: 1.0, w: 1.0 })).collect();
        let l = lines(&f, w, h, ppm, 2.0, 0.2);
        assert!(l.len() > 10);
        for (p, _) in &l {
            let (a, b) = (p[0], p[p.len() - 1]);
            let n = (b.0 - a.0).hypot(b.1 - a.1);
            assert!(((b.0 - a.0) * d.0 + (b.1 - a.1) * d.1) / n > 0.97);
            assert!(p.iter().all(|q| q.0 > 19.0));
        }
    }
}
