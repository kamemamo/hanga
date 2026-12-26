//! 浮世絵の遠近: 手前の物を大きく、遠くの物を小さく、山を高くする。
//! 描いた絵を伸び縮みさせるのではなく、触れ合う物を 1 つの組として、組ごとに足元を動かさずに場面の中で大きくする。
//! 形そのものが変わるので、線も影も霞も、大きくなった姿に合う。

use crate::math::*;
use rayon::prelude::*;

/// 組（または物）を囲む箱。座標は、カメラを原点とした東・北・上
#[derive(Clone, Copy, Debug)]
struct Hako {
    lo: [f32; 3],
    hi: [f32; 3],
}
impl Hako {
    const NONE: Hako = Hako { lo: [f32::MAX; 3], hi: [f32::MIN; 3] };
    fn add(self, o: Hako) -> Hako {
        Hako { lo: std::array::from_fn(|k| self.lo[k].min(o.lo[k])), hi: std::array::from_fn(|k| self.hi[k].max(o.hi[k])) }
    }
    fn size(&self, k: usize) -> f32 {
        self.hi[k] - self.lo[k]
    }
    fn mid(&self, k: usize) -> f32 {
        (self.lo[k] + self.hi[k]) / 2.0
    }
    fn wide(&self) -> f32 {
        self.size(0).max(self.size(1))
    }
    /// カメラから真ん中までの、水平な距離
    fn dist(&self) -> f32 {
        self.mid(0).hypot(self.mid(1))
    }
    fn hits(&self, o: &Hako, e: f32) -> bool {
        (0..3).all(|k| self.lo[k] <= o.hi[k] + e && o.lo[k] <= self.hi[k] + e)
    }
    /// 真上から見て、点が中にあるか
    fn covers(&self, x: f32, y: f32) -> bool {
        x >= self.lo[0] && x <= self.hi[0] && y >= self.lo[1] && y <= self.hi[1]
    }
}

/// 組の動かし方。真ん中と足元を動かさずに side 倍・tall 倍にして、lift だけ持ち上げる
#[derive(Clone, Copy, Debug, PartialEq)]
struct Move {
    c: [f32; 3],
    side: f32,
    tall: f32,
    lift: f32,
}
impl Move {
    const STAY: Move = Move { c: [0.0; 3], side: 1.0, tall: 1.0, lift: 0.0 };
    fn at(&self, p: [f32; 3]) -> [f32; 3] {
        let c = self.c;
        [c[0] + (p[0] - c[0]) * self.side, c[1] + (p[1] - c[1]) * self.side, c[2] + (p[2] - c[2]) * self.tall + self.lift]
    }
    fn hako(&self, h: &Hako) -> Hako {
        Hako { lo: self.at(h.lo), hi: self.at(h.hi) }
    }
}

/// 物ごとの動かし方と、つながった組の箱を決める。seen はその箱が絵に写るか、top は点が絵のどの高さに写るか（下端 −1、上端 1）
fn plan(h: &[Hako], seen: impl Fn(&Hako) -> bool, top: impl Fn([f32; 3]) -> f32, k: f32) -> (Vec<Move>, Vec<(Hako, Move)>) {
    let n = h.len();
    let mut out = vec![Move::STAY; n];
    // 地面や道のような平らな物は動かさない（あとで、建物の床だけは建物に付ける）
    let flat: Vec<bool> = h.iter().map(|h| h.size(2) < 0.15 * h.size(0).min(h.size(1))).collect();
    let near = (0..n).filter(|&i| !flat[i] && seen(&h[i]) && h[i].wide().max(h[i].size(2)) > 0.08 * h[i].dist()).map(|i| h[i].dist()).fold(f32::MAX, f32::min);
    if near == f32::MAX {
        return (out, vec![]);
    }
    // 山: ずっと遠くにあって、大きく見える物
    let mount: Vec<bool> = (0..n).map(|i| !flat[i] && h[i].dist() > near * 5.0 && h[i].wide() > 0.3 * h[i].dist() && !h[i].covers(0.0, 0.0)).collect();
    // 触れ合う物をつなぐ。東西に並べて、重なる範囲だけを比べる
    let mut up: Vec<usize> = (0..n).collect();
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    let mut ids: Vec<usize> = (0..n).filter(|&i| !flat[i] && !mount[i]).collect();
    ids.sort_by(|&a, &b| h[a].lo[0].total_cmp(&h[b].lo[0]));
    let e = near * 0.002;
    let mut live: Vec<usize> = vec![];
    for &i in &ids {
        live.retain(|&j| h[j].hi[0] + e >= h[i].lo[0]);
        for &j in &live {
            if h[i].hits(&h[j], e) {
                let (a, b) = (root(&mut up, i), root(&mut up, j));
                up[a] = b;
            }
        }
        live.push(i);
    }
    // 建物の台や床は、その上に立つ物をつなぐ。上の物が広く覆っていなければ、地面とみなす
    let mut boxes: std::collections::HashMap<usize, Hako> = Default::default();
    for &i in &ids {
        let r = root(&mut up, i);
        let b = boxes.entry(r).or_insert(Hako::NONE);
        *b = b.add(h[i]);
    }
    let area = |h: &Hako| h.size(0) * h.size(1);
    let mut slabs: Vec<usize> = (0..n).filter(|&i| flat[i] && !h[i].covers(0.0, 0.0) && h[i].wide() < 0.8 * h[i].dist() && h[i].wide() > 0.03 * h[i].dist()).collect();
    slabs.sort_by(|&a, &b| area(&h[a]).total_cmp(&area(&h[b])));
    for i in slabs {
        let on: Vec<usize> = boxes.iter().filter(|(_, b)| b.hits(&h[i], e) && h[i].covers(b.mid(0), b.mid(1))).map(|(&r, _)| r).collect();
        let all = on.iter().fold(Hako::NONE, |a, r| a.add(boxes[r]));
        if on.is_empty() || area(&h[i]) > 1.6 * area(&all) {
            continue;
        }
        for r in on {
            boxes.remove(&r);
            up[r] = i;
        }
        boxes.insert(i, all.add(h[i]));
        ids.push(i);
    }
    let mut no = vec![usize::MAX; n];
    let mut set: Vec<Hako> = vec![];
    let mut of = vec![usize::MAX; n];
    for &i in &ids {
        let r = root(&mut up, i);
        if no[r] == usize::MAX {
            no[r] = set.len();
            set.push(Hako::NONE);
        }
        of[i] = no[r];
        set[no[r]] = set[no[r]].add(h[i]);
    }
    // 組の大きさ: 見かけの大きさが、距離の 1 乗でなく 1 + 0.6 k 乗で小さくなるようにする
    let big = |h: &Hako| seen(h) && h.wide().max(h.size(2)) > 0.03 * h.dist();
    let d: Vec<f32> = set.iter().filter(|h| big(h)).map(|h| h.dist()).collect();
    let (a, b) = d.iter().fold((f32::MAX, 0.0f32), |(a, b), &d| (a.min(d), b.max(d)));
    let mid = if d.is_empty() { 1.0 } else { (a.max(1e-6) * b.max(1e-6)).sqrt() };
    let mut mv: Vec<Move> = set
        .iter()
        .map(|h| {
            // カメラが中にある建物と、絵いっぱいに広がる建物は動かさない
            let s = if h.covers(0.0, 0.0) || h.wide() > 0.8 * h.dist() || d.is_empty() { 1.0 } else { (0.6 * k * (mid / h.dist().max(1e-6)).ln().clamp(-1.2, 1.2)).exp() };
            Move { c: [h.mid(0), h.mid(1), h.lo[2]], side: s, tall: s, lift: 0.0 }
        })
        .collect();
    // 大きくして、ほかの組やカメラにぶつかるなら、ぶつからない所まで戻す
    for i in 0..set.len() {
        if mv[i].side <= 1.0 || !big(&set[i]) {
            mv[i].side = mv[i].side.min(1.0);
            mv[i].tall = mv[i].side;
            continue;
        }
        let s = mv[i].side;
        let eye = Hako { lo: [-near * 0.25; 3], hi: [near * 0.25; 3] };
        for t in (0..=8).rev() {
            let s = lerp(1.0, s, t as f32 / 8.0);
            (mv[i].side, mv[i].tall) = (s, s);
            let b = mv[i].hako(&set[i]);
            let hit = (0..set.len()).any(|j| j != i && big(&set[j]) && b.hits(&mv[j].hako(&set[j]), 0.0) && !set[i].hits(&set[j], 0.0));
            if !hit && !(b.hits(&Hako { lo: [eye.lo[0], eye.lo[1], b.lo[2]], hi: [eye.hi[0], eye.hi[1], b.hi[2]] }, 0.0)) {
                break;
            }
        }
    }
    // 山は、横はそのままで高くする
    for i in (0..n).filter(|&i| mount[i]) {
        let g = (0..n)
            .filter(|&j| flat[j] && h[j].size(2) < 0.05 * h[j].wide() && h[j].covers(h[i].mid(0), h[i].mid(1)))
            .map(|j| h[j].hi[2])
            .fold(h[i].lo[2], f32::max)
            .min(h[i].hi[2]);
        // 頂が絵の外へ出ない高さまで
        let peak = |t: f32| top([h[i].mid(0), h[i].mid(1), g + (h[i].hi[2] - g) * t]);
        let mut tall = 1.0 + 0.7 * k;
        while tall > 1.0 && peak(1.0) < 0.86 && peak(tall) > 0.86 {
            tall = (tall - 0.02).max(1.0);
        }
        out[i] = Move { c: [h[i].mid(0), h[i].mid(1), g], side: 1.0, tall, lift: 0.0 };
        // 山の上の物は、足元の高さに合わせて持ち上げる
        for (s, m) in set.iter().zip(&mut mv) {
            if h[i].covers(s.mid(0), s.mid(1)) && s.lo[2] > g + 0.02 * h[i].size(2) {
                m.lift = (s.lo[2] - g) * (tall - 1.0);
            }
        }
    }
    for i in 0..n {
        if of[i] != usize::MAX {
            out[i] = mv[of[i]];
        } else if flat[i] {
            // 建物の床や平らな屋根は、それを囲む組に付ける
            let own = (0..set.len()).find(|&s| {
                let q = &set[s];
                q.covers(h[i].mid(0), h[i].mid(1)) && h[i].size(0) * h[i].size(1) < 3.0 * q.size(0) * q.size(1) && h[i].lo[2] <= q.hi[2] + e && h[i].hi[2] >= q.lo[2] - e && h[i].wide() < 1.8 * q.wide()
            });
            if let Some(s) = own {
                out[i] = mv[s];
            }
        }
    }
    (out, set.into_iter().zip(mv).collect())
}

/// 形を動かす。pos・nor はカメラの座標（右・奥・上）。east・up はカメラの座標で見た、場面の東と上。
/// lens は投影の横と縦の倍率と、縦のずれ（画面の半分を 1 とする）
pub fn warp(pos: &mut [V3], nor: &mut [V3], to: &[u32], lines: &mut [Vec<V3>], east: V3, up: V3, lens: (f32, f32, f32), k: f32) {
    let north = up.cross(east).unit();
    let inn = |p: V3| [p.dot(east), p.dot(north), p.dot(up)];
    let out = |q: [f32; 3]| east * q[0] + north * q[1] + up * q[2];
    let mut at = vec![0];
    at.extend((1..to.len()).filter(|&t| to[t] != to[t - 1]));
    if !to.is_empty() {
        at.push(to.len());
    }
    let pos_ = &*pos;
    let h: Vec<Hako> = at
        .par_windows(2)
        .map(|w| pos_[w[0] * 3..w[1] * 3].iter().fold(Hako::NONE, |h, &p| h.add(Hako { lo: inn(p), hi: inn(p) })))
        .collect();
    let seen = |h: &Hako| {
        (0..27).any(|c| {
            let p = out(std::array::from_fn(|k| lerp(h.lo[k], h.hi[k], (c / 3usize.pow(k as u32) % 3) as f32 / 2.0)));
            p.y > 0.0 && (p.x * lens.0).abs() < p.y && (p.z * lens.1).abs() < p.y
        })
    };
    let top = |q: [f32; 3]| {
        let p = out(q);
        if p.y > 0.0 { lens.1 * p.z / p.y - lens.2 } else { 1.0 }
    };
    let (mv, set) = plan(&h, seen, top, k);
    let (mut p, mut n) = (pos, nor);
    let mut jobs = vec![];
    for (w, &m) in at.windows(2).zip(&mv) {
        let c = (w[1] - w[0]) * 3;
        let (a, b) = std::mem::take(&mut p).split_at_mut(c);
        let (e, f) = std::mem::take(&mut n).split_at_mut(c);
        (p, n) = (b, f);
        if m != Move::STAY {
            jobs.push((a, e, m));
        }
    }
    jobs.into_par_iter().for_each(|(p, n, m)| {
        p.par_iter_mut().for_each(|p| *p = out(m.at(inn(*p))));
        if m.side != m.tall {
            n.par_iter_mut().for_each(|n| {
                let q = inn(*n);
                *n = out([q[0] / m.side, q[1] / m.side, q[2] / m.tall]).unit();
            });
        }
    });
    // 電線のような線は、両端の物に付いていく
    for l in lines.iter_mut().filter(|l| l.len() > 1) {
        let go = |p: V3| {
            let q = inn(p);
            let e = |h: &Hako| 0.05 * h.wide().max(h.size(2));
            let m = set.iter().find(|(h, _)| h.hits(&Hako { lo: q, hi: q }, e(h)));
            m.map_or(V3::default(), |(_, m)| out(m.at(q)) - p)
        };
        let (a, b) = (go(l[0]), go(l[l.len() - 1]));
        let len: f32 = l.windows(2).map(|p| (p[1] - p[0]).len()).sum();
        let (mut s, mut last) = (0.0, l[0]);
        for p in l.iter_mut() {
            s += (*p - last).len();
            last = *p;
            *p = *p + a + (b - a) * (s / len.max(1e-9));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hako(x: f32, y: f32, w: f32, z: f32) -> Hako {
        Hako { lo: [x - w / 2.0, y - w / 2.0, 0.0], hi: [x + w / 2.0, y + w / 2.0, z] }
    }

    #[test]
    fn near_grows_far_shrinks_and_parts_stay_together() {
        let house = hako(-3.0, 10.0, 4.0, 3.0);
        let roof = Hako { lo: [-5.5, 7.5, 3.0], hi: [-0.5, 12.5, 4.5] };
        let floor = Hako { lo: [-4.9, 8.1, 0.1], hi: [-1.1, 11.9, 0.2] };
        let mut ground = hako(0.0, 0.0, 900.0, 0.0);
        ground.lo[2] = -0.1;
        let h = [ground, house, roof, floor, hako(8.0, 40.0, 4.0, 3.0), hako(20.0, 400.0, 300.0, 100.0)];
        let (m, _) = plan(&h, |_| true, |_| 0.0, 1.0);
        assert_eq!(m[0], Move::STAY);
        assert!(m[1].side > 1.2 && m[1] == m[2] && m[1] == m[3]);
        assert!(m[4].side < 0.9);
        assert!(m[5].side == 1.0 && m[5].tall > 1.6);
        // 足元は動かない
        assert_eq!(m[1].at([-3.0, 10.0, 0.0]), [-3.0, 10.0, 0.0]);
    }

    #[test]
    fn a_base_joins_the_posts_on_it_but_the_ground_does_not() {
        let base = Hako { lo: [-4.0, 16.0, 0.0], hi: [4.0, 24.0, 0.5] };
        let post = |x: f32, y: f32| Hako { lo: [x - 0.1, y - 0.1, 0.5], hi: [x + 0.1, y + 0.1, 3.0] };
        let ground = Hako { lo: [-50.0, 2.0, -0.1], hi: [50.0, 90.0, 0.0] };
        let h = [ground, base, post(-3.9, 16.1), post(3.9, 16.1), post(-3.9, 23.9), post(3.9, 23.9), hako(20.0, 80.0, 6.0, 5.0)];
        let (m, _) = plan(&h, |_| true, |_| 0.0, 1.0);
        assert_eq!(m[0], Move::STAY);
        assert!(m[1].side > 1.05 && (2..6).all(|i| m[i] == m[1]) && m[6].side < 1.0);
    }

    #[test]
    fn stops_before_hitting_a_neighbor_or_the_eye() {
        let h = [hako(-1.2, 6.0, 2.0, 6.0), hako(1.2, 6.5, 2.0, 6.0), hako(0.0, 60.0, 4.0, 4.0)];
        let (m, _) = plan(&h, |_| true, |_| 0.0, 1.5);
        assert!(!m[0].hako(&h[0]).hits(&m[1].hako(&h[1]), 0.0));
        let h = [hako(0.0, 2.5, 3.0, 6.0), hako(0.0, 60.0, 4.0, 4.0)];
        let (m, _) = plan(&h, |_| true, |_| 0.0, 1.5);
        assert!(m[0].hako(&h[0]).lo[1] > 0.0);
    }
}
