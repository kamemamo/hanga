//! 筆: 彫る前の下絵の線に、筆の抑揚を付ける。
//! 面の境目の短い線を、まっすぐ続くものどうしで 1 本の筆運びにつなぎ、角では筆を置き直す。
//! 太さは、入りの打ち込み、曲がりでの太り、終わりの抜きで変わる。

use crate::math::*;
use std::collections::HashMap;

pub type Line = (Vec<(f32, f32)>, Vec<f32>);

/// 筆運びの端の様子
#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    /// どこにもつながらない端。はらって抜く
    Free,
    /// ほかの線に突き当たる端
    Touch,
    /// 角。次の線と閉じたままにする
    Corner,
    /// 絵の縁で切れる端。太さを変えない
    Cut,
}

/// 分かれ目で、向こう側へまっすぐ続く線どうしをつなぐ。返すのは、つないだ線と、輪かどうか
fn join(raw: Vec<Line>, ppm: f32) -> Vec<(Line, bool)> {
    // 端 = 線の番号 × 2 + (0 始め / 1 終わり)
    let look = ((1.6 * ppm) as usize).max(5);
    let key = |p: (f32, f32)| (p.0 as i32, p.1 as i32);
    let mut nodes: Vec<Vec<usize>> = vec![];
    let mut at: HashMap<(i32, i32), usize> = HashMap::new();
    for (i, (p, _)) in raw.iter().enumerate() {
        for (e, q) in [(2 * i, p[0]), (2 * i + 1, p[p.len() - 1])] {
            let n = *at.entry(key(q)).or_insert_with(|| {
                nodes.push(vec![]);
                nodes.len() - 1
            });
            nodes[n].push(e);
        }
    }
    // 端から線の中へ向かう向きと、その辺りの太さ
    let out = |e: usize| -> ((f32, f32), f32) {
        let (p, w) = &raw[e / 2];
        let k = look.min(p.len() - 1);
        let (a, b, w) = if e % 2 == 0 { (p[0], p[k], w[k]) } else { (p[p.len() - 1], p[p.len() - 1 - k], w[p.len() - 1 - k]) };
        let l = (b.0 - a.0).hypot(b.1 - a.1).max(1e-6);
        (((b.0 - a.0) / l, (b.1 - a.1) / l), w)
    };
    let mut mate = vec![usize::MAX; raw.len() * 2];
    for es in &nodes {
        let mut pairs = vec![];
        for (i, &a) in es.iter().enumerate() {
            for &b in &es[i + 1..] {
                let ((da, wa), (db, wb)) = (out(a), out(b));
                let turn = da.0 * db.0 + da.1 * db.1; // −1 ならまっすぐ
                if turn < -0.80 {
                    // 太さの近いものを先に
                    pairs.push((turn + 0.5 * (1.0 - wa.min(wb) / wa.max(wb).max(1e-6)), a, b));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, a, b) in pairs {
            if mate[a] == usize::MAX && mate[b] == usize::MAX {
                (mate[a], mate[b]) = (b, a);
            }
        }
    }
    let mut used = vec![false; raw.len()];
    let mut res = vec![];
    // つながらない端から先に、残りは輪として
    let starts: Vec<usize> = (0..raw.len() * 2).filter(|&e| mate[e] == usize::MAX).chain((0..raw.len()).map(|i| 2 * i)).collect();
    for s in starts {
        if used[s / 2] {
            continue;
        }
        let (mut p, mut w): Line = (vec![], vec![]);
        let mut e = s;
        loop {
            used[e / 2] = true;
            let (q, v) = &raw[e / 2];
            let skip = !p.is_empty() as usize;
            if e % 2 == 0 {
                p.extend(q.iter().skip(skip));
                w.extend(v.iter().skip(skip));
            } else {
                p.extend(q.iter().rev().skip(skip));
                w.extend(v.iter().rev().skip(skip));
            }
            e = mate[e ^ 1];
            if e == usize::MAX || used[e / 2] {
                break;
            }
        }
        let ring = p.len() > 8 && p[0] == p[p.len() - 1] && (e != usize::MAX || mate[s] != usize::MAX || raw.len() == 1 || nodes[at[&key(p[0])]].len() == 2);
        res.push(((p, w), ring));
    }
    res
}

/// 鋭く曲がる所の番号
fn corners(p: &[(f32, f32)], ring: bool, ppm: f32) -> Vec<usize> {
    let n = p.len() as isize;
    let l = ((1.5 * ppm) as isize).max(6);
    if n < 2 * l + 2 {
        return vec![];
    }
    let get = |i: isize| if ring { p[i.rem_euclid(n - 1) as usize] } else { p[i.clamp(0, n - 1) as usize] };
    let turn: Vec<f32> = (0..n)
        .map(|i| {
            if !ring && (i < l || i >= n - l) {
                return 0.0;
            }
            let (a, b, c) = (get(i - l), get(i), get(i + l));
            let (u, v) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
            (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1).abs()
        })
        .collect();
    let m = if ring { n - 1 } else { n };
    (0..m)
        .filter(|&i| {
            let t = turn[i as usize];
            t > 0.80
                && (-l..=l).all(|k| {
                    let j = if ring { (i + k).rem_euclid(m) } else { (i + k).clamp(0, m - 1) };
                    // 同じ値が並ぶときは、番号の小さい方だけ
                    turn[j as usize] < t || (turn[j as usize] == t && (j >= i || k == 0))
                })
        })
        .map(|i| i as usize)
        .collect()
}

/// 面の境目の線（格子の点の並びと太さ）を、筆の線にする。power は抑揚の強さ
pub fn brush(raw: Vec<Line>, w: usize, h: usize, ppm: f32, power: f32) -> Vec<Line> {
    // 端にいくつの線が集まるか
    let mut deg: HashMap<(i32, i32), u32> = HashMap::new();
    for (p, _) in &raw {
        for q in [p[0], p[p.len() - 1]] {
            *deg.entry((q.0 as i32, q.1 as i32)).or_default() += 1;
        }
    }
    let kind = |q: (f32, f32)| {
        if q.0 <= 1.0 || q.1 <= 1.0 || q.0 >= w as f32 - 1.0 || q.1 >= h as f32 - 1.0 {
            End::Cut
        } else if deg.get(&(q.0 as i32, q.1 as i32)).is_none_or(|&d| d < 2) {
            End::Free
        } else {
            End::Touch
        }
    };
    let mut res = vec![];
    for ((mut p, mut wd), ring) in join(raw, ppm) {
        let mut cs = corners(&p, ring, ppm);
        let (first, last);
        let mut loops = false;
        if ring {
            // 輪は、角か、いちばん上から描き始める
            p.pop();
            wd.pop();
            let smooth = cs.is_empty();
            let s = cs.first().copied().unwrap_or_else(|| (0..p.len()).min_by(|&a, &b| p[a].1.total_cmp(&p[b].1)).unwrap());
            p.rotate_left(s);
            wd.rotate_left(s);
            p.push(p[0]);
            wd.push(wd[0]);
            cs = cs.iter().skip(1).map(|c| c - s).collect();
            first = if smooth { End::Touch } else { End::Corner };
            loops = smooth;
            last = first;
        } else {
            first = kind(p[0]);
            last = kind(p[p.len() - 1]);
        }
        let mut at = vec![0];
        at.extend(cs);
        at.push(p.len() - 1);
        for (k, c) in at.windows(2).enumerate() {
            if ((c[1] - c[0]) as f32) < 0.7 * ppm {
                continue;
            }
            let (mut q, mut v) = (p[c[0]..=c[1]].to_vec(), wd[c[0]..=c[1]].to_vec());
            let mut a = if k == 0 { first } else { End::Corner };
            let mut b = if k + 2 == at.len() { last } else { End::Corner };
            // 筆は、上から下、左から右へ運ぶ。抜くのは、つながらない端
            let (s, t) = (q[0], q[q.len() - 1]);
            let back = if (a == End::Free) != (b == End::Free) { a == End::Free } else { (t.0 - s.0) * 0.5 + (t.1 - s.1) < 0.0 };
            if back {
                q.reverse();
                v.reverse();
                std::mem::swap(&mut a, &mut b);
            }
            let mut l = stroke(q, v, a, b, ppm, power, res.len() as f32);
            if loops {
                // 角のない輪は、描き始めと反対の側でいちばん太い
                let n = l.1.len() as f32;
                for (i, w) in l.1.iter_mut().enumerate() {
                    *w *= 1.0 + 0.45 * power * (std::f32::consts::PI * i as f32 / n).sin();
                }
            }
            res.push(l);
        }
    }
    res
}

/// 1 回の筆運び。a から入り、b で終わる
fn stroke(p: Vec<(f32, f32)>, wd: Vec<f32>, a: End, b: End, ppm: f32, power: f32, seed: f32) -> Line {
    let n = p.len();
    let r = ((0.55 * ppm) as usize).max(2);
    // 格子の段々をならす。端は動かさない
    let mut q = Vec::with_capacity(n);
    let mut base = Vec::with_capacity(n);
    for i in 0..n {
        let m = r.min(i).min(n - 1 - i);
        let (mut sx, mut sy, mut sw, mut s) = (0.0, 0.0, 0.0, 0.0);
        for j in i - m..=i + m {
            let g = 1.0 + (std::f32::consts::PI * (j as f32 - i as f32) / (m as f32 + 1.0)).cos();
            sx += p[j].0 * g;
            sy += p[j].1 * g;
            sw += wd[j] * g;
            s += g;
        }
        q.push((sx / s, sy / s));
        base.push(sw / s);
    }
    // 紙の上の長さ（mm）
    let mut len = vec![0.0f32; n];
    for i in 1..n {
        len[i] = len[i - 1] + (q[i].0 - q[i - 1].0).hypot(q[i].1 - q[i - 1].1) / ppm;
    }
    let all = len[n - 1].max(1e-3);
    let w0 = base[n / 2] / ppm;
    let l = ((1.8 * ppm) as usize).max(6);
    let mut o = Vec::with_capacity(n);
    let mut moved = Vec::with_capacity(n);
    for i in 0..n {
        let (s, e) = (len[i], all - len[i]);
        let (i0, i1) = (i.saturating_sub(l), (i + l).min(n - 1));
        let (u, v) = ((q[i].0 - q[i0].0, q[i].1 - q[i0].1), (q[i1].0 - q[i].0, q[i1].1 - q[i].1));
        let bend = if i0 == i || i1 == i { 0.0 } else { (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1).abs() };
        let d = (q[i1].0 - q[i0].0, q[i1].1 - q[i0].1);
        let dl = d.0.hypot(d.1).max(1e-6);
        // 息づかい（長い波）、曲がりでの太り、縦の線の重さ
        let mut f = lerp(0.50, 1.35, noise(s / 15.0, seed * 1.7, 11)) + 0.75 * smooth(0.10, 0.75, bend) + 0.18 * (d.1 / dl).abs();
        // 入り: 細く当てて、すぐ打ち込む
        let press = 5.0 * w0;
        if a == End::Free || a == End::Corner {
            f += 0.60 * (-((s - 0.8 * press) / press).powi(2)).exp() * smooth(8.0, 30.0, all);
        }
        if a != End::Cut {
            let from = if a == End::Free { 0.30 } else { 0.60 };
            f *= lerp(from, 1.0, smooth(0.0, 0.8 * press, s));
        }
        // 終わり: 力を抜いて細くなる。つながらない端は、はらう
        let (to, over) = match b {
            End::Free => (0.05, 0.50 * all.min(40.0)),
            End::Touch => (0.22, 0.40 * all.min(40.0)),
            End::Corner => (0.40, 0.34 * all.min(40.0)),
            End::Cut => (1.0, 1.0),
        };
        f *= lerp(to, 1.0, (e / over.max(1e-3)).min(1.0).powf(0.75));
        o.push(base[i] * (1.0 + power * (f - 1.0)).max(0.05));
        // 手のゆれ。端では 0
        let sway = 0.13 * ppm * power * (noise(s / 9.0, seed * 2.3, 12) - 0.5) * 2.0 * smooth(0.0, 4.0, s.min(e));
        moved.push((q[i].0 - d.1 / dl * sway, q[i].1 + d.0 / dl * sway));
    }
    (moved, o)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn seg(a: (i32, i32), b: (i32, i32)) -> Line {
        let n = (b.0 - a.0).abs().max((b.1 - a.1).abs());
        let p: Vec<_> = (0..=n).map(|i| ((a.0 + (b.0 - a.0) * i / n) as f32, (a.1 + (b.1 - a.1) * i / n) as f32)).collect();
        (p.clone(), vec![3.0; p.len()])
    }
    #[test]
    fn straight_lines_join_across_a_junction() {
        // T の字: 横の 2 本は 1 本に、縦は突き当たる別の線に
        let r = brush(vec![seg((50, 100), (150, 100)), seg((150, 100), (250, 100)), seg((150, 100), (150, 200))], 400, 400, 7.0, 1.0);
        assert_eq!(r.len(), 2);
        assert!(r.iter().any(|l| l.0.len() == 201));
    }
    #[test]
    fn a_free_stroke_presses_in_and_sweeps_out() {
        let (_, w) = brush(vec![seg((50, 50), (50, 350))], 400, 400, 7.0, 1.0).remove(0);
        let max = w[5..60].iter().cloned().fold(0.0, f32::max);
        assert!(w[0] < max * 0.5 && w[300] < max * 0.12 && max > w[150], "{} {max} {} {}", w[0], w[150], w[300]);
    }
    #[test]
    fn a_square_is_four_strokes_that_stay_closed() {
        let mut p = seg((100, 100), (200, 100));
        for s in [seg((200, 100), (200, 200)), seg((200, 200), (100, 200)), seg((100, 200), (100, 100))] {
            p.0.extend(&s.0[1..]);
            p.1.extend(&s.1[1..]);
        }
        let r = brush(vec![p], 400, 400, 7.0, 1.0);
        assert_eq!(r.len(), 4);
        for (p, w) in &r {
            let e = p[p.len() - 1];
            assert!(w.iter().all(|&w| w > 1.0), "閉じた形の線が途切れる");
            assert!(r.iter().any(|q| q.0[0] == e || (q.0[q.0.len() - 1] == e && q.0[0] != p[0])));
        }
    }
}
