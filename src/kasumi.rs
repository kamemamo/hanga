//! すやり霞: 横にたなびく、端の丸い霞の帯。
//! 帯は紙の上の模様ではなく、場面の決まった奥行きに立つ。手前の物は帯の前に出て、奥の物は隠れる。

use crate::math::*;
use rayon::prelude::*;

/// 写っている物
pub struct Mono {
    /// 奥行き。掛け算で比べられるように、対数にしておく
    pub far: f32,
    /// 絵の中の下端（mm）
    pub foot: f32,
    /// 絵に占める割合
    pub area: f32,
}

/// 帯
#[derive(Clone, Copy, Debug)]
pub struct Obi {
    /// 立つ奥行き（Mono と同じ物差し）
    pub far: f32,
    /// 帯の真ん中の高さ（mm）
    pub y: f32,
    /// 右の端から出るか
    pub right: bool,
}

/// 帯を立てる所を決める。物と物の間がいちばん空いた奥行きから順に使い、その奥の物の裾を隠す。
/// oku があれば、最初の帯はその奥行きに立てる。down は見下ろす絵で、帯は絵の上下の端から、すべての物の前に出す。tall は帯の高さ（mm）
pub fn place(mono: &mut [Mono], dan: usize, oku: Option<f32>, down: bool, tall: f32, horizon: f32, hmm: f32, flip: bool) -> Vec<Obi> {
    if down && oku.is_none() {
        // 見る人と地面の間にたなびく。上、下、上の内側、下の内側の順
        return (0..dan)
            .map(|k| {
                let y = tall * (0.32 + 1.05 * (k / 2) as f32);
                Obi { far: f32::MIN, y: if k % 2 == 0 { y } else { hmm - y }, right: (k % 4 == 0 || k % 4 == 3) != flip }
            })
            .collect();
    }
    mono.sort_by(|a, b| a.far.total_cmp(&b.far));
    // 奥行き d より奥の物のうち、いちばん近い一群の裾。なければ地平線
    let foot = |d: f32| {
        let back: Vec<&Mono> = mono.iter().filter(|m| m.far > d).collect();
        let Some(first) = back.first() else { return horizon };
        let (mut s, mut n) = (0.0, 0.0);
        for m in back.iter().filter(|m| m.far < first.far + 0.35) {
            s += m.foot * m.area;
            n += m.area;
        }
        s / n
    };
    let mut gaps: Vec<(f32, f32)> = mono.windows(2).map(|m| (m[1].far - m[0].far, lerp(m[0].far, m[1].far, 0.25))).filter(|g| g.0 > 0.02).collect();
    gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut deep: Vec<f32> = oku.into_iter().collect();
    for (k, g) in gaps.into_iter().enumerate() {
        // いちばん空いた所のほかは、十分に空いた所だけ。近すぎる奥行きには重ねて立てない
        if (k == 0 || g.0 > 0.26) && deep.iter().all(|d| (d - g.1).abs() > 0.26) {
            deep.push(g.1);
        }
    }
    if deep.is_empty() {
        // 間がなければ、すべての物の後ろに立てる
        deep.push(mono.last().map_or(0.0, |m| m.far + 0.2));
    }
    deep.truncate(dan);
    let mut out: Vec<Obi> = vec![];
    let fit = |y: f32| y.clamp(tall * 0.7, (hmm - tall * 0.7).max(tall * 0.7));
    for &far in &deep {
        let y = fit(foot(far) - tall * 0.25);
        // 高さの重なる帯は、上へずらす
        let y = out.iter().fold(y, |y, o: &Obi| if (o.y - y).abs() < tall * 1.3 { fit(o.y - tall * 1.5) } else { y });
        out.push(Obi { far, y, right: false });
    }
    // 残りは、いちばん奥の帯と同じ奥行きで、空の方へ重ねる
    let back = deep.iter().copied().fold(f32::MIN, f32::max);
    while out.len() < dan {
        let top = out.iter().map(|o| o.y).fold(f32::MAX, f32::min);
        out.push(Obi { far: back, y: fit(top - tall * 1.7), right: false });
    }
    // 上から順に、左右を入れ替えて出す
    out.sort_by(|a, b| a.y.total_cmp(&b.y));
    for (k, o) in out.iter_mut().enumerate() {
        o.right = (k % 2 == 0) != flip;
    }
    out
}

/// 帯の段の数
const ROWS: usize = 5;

/// 帯の形。画素ごとに、帯の中かどうか。tall は帯の高さ（mm）
pub fn shape(o: &Obi, seed: i32, w: usize, h: usize, ppm: f32, tall: f32) -> Vec<bool> {
    let wmm = w as f32 / ppm;
    let t = tall / ROWS as f32;
    // 段ごとの、指のように伸びる長さ
    let id = seed * 31 + (o.right as i32);
    let turn = hash(id, 0, 80) < 0.5;
    let rows: [(f32, f32); ROWS] = std::array::from_fn(|k| {
        let k = if turn { ROWS - 1 - k } else { k };
        let r = |s: u32| hash(k as i32, id, s);
        // 長い指と短い指を交互に出す
        let b = [0.36, 0.66, 0.46, 0.84, 0.54][k] + (r(81) - 0.5) * 0.14;
        // 外側の段は、画面の端につながらずに浮く
        let a = if k % (ROWS - 1) != 0 { -0.2 } else { lerp(0.04, 0.22, r(82)) };
        (a, b)
    });
    // 升目の上で角を丸める。まず出っ張りを、次に切れ込みを、円の形にする
    let s = t / 12.0;
    let pad = 14usize;
    let (gw, gh) = ((wmm / s) as usize + 2 * pad, 12 * ROWS + 2 * pad);
    let top = o.y - tall / 2.0;
    let on: Vec<bool> = (0..gw * gh)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % gw, i / gw);
            let u = (x as f32 - pad as f32) * s / wmm;
            let u = if o.right { 1.0 - u } else { u };
            y >= pad && y < pad + 12 * ROWS && {
                let (a, b) = rows[(y - pad) / 12];
                u >= a && u < b
            }
        })
        .collect();
    let near = |m: &[bool], want: bool, r: f32| -> Vec<bool> {
        let k = r as i32;
        let disc: Vec<(i32, i32)> = (-k..=k).flat_map(|y| (-k..=k).map(move |x| (x, y))).filter(|d| (d.0 * d.0 + d.1 * d.1) as f32 <= r * r).collect();
        (0..gw * gh)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % gw) as i32, (i / gw) as i32);
                disc.iter().any(|d| {
                    let (x, y) = ((x + d.0).clamp(0, gw as i32 - 1), (y + d.1).clamp(0, gh as i32 - 1));
                    m[y as usize * gw + x as usize] == want
                })
            })
            .collect()
    };
    let not = |m: Vec<bool>| -> Vec<bool> { m.into_iter().map(|b| !b).collect() };
    let r = 5.6;
    let thin = not(near(&on, false, r));
    let open = near(&near(&thin, true, r), true, r);
    let m = not(near(&open, false, r));
    let soft = crate::carve::blur(&m.iter().map(|&b| b as u8 as f32).collect::<Vec<_>>(), gw, gh, 1.4);
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % w) as f32 / ppm, (i / w) as f32 / ppm);
            // 手で彫る線のゆれ
            let y = y + (noise(x * 0.03, id as f32, 83) - 0.5) * t * 0.5;
            let (gx, gy) = (x / s + pad as f32, (y - top) / s + pad as f32);
            if gy < 0.0 || gy >= gh as f32 - 1.0 || gx >= gw as f32 - 1.0 {
                return false;
            }
            let (x, y) = (gx as usize, gy as usize);
            let at = |x: usize, y: usize| soft[y * gw + x];
            let (fx, fy) = (gx.fract(), gy.fract());
            lerp(lerp(at(x, y), at(x + 1, y), fx), lerp(at(x, y + 1), at(x + 1, y + 1), fx), fy) > 0.5
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stands_in_the_widest_gap_at_the_foot_of_what_is_behind() {
        let m = |d: f32, foot| Mono { far: d.ln(), foot, area: 0.1 };
        let mut a = [m(300.0, 120.0), m(8.0, 200.0), m(10.0, 190.0), m(30.0, 150.0)];
        let o = place(&mut a, 1, None, false, 20.0, 130.0, 240.0, false);
        assert!(o[0].far > 30f32.ln() && o[0].far < 300f32.ln());
        assert!((o[0].y - 115.0).abs() < 0.1);
        // 段を増やしても、重ならない
        let o = place(&mut a, 3, None, false, 20.0, 130.0, 240.0, false);
        assert!(o.len() == 3 && o.windows(2).all(|o| o[1].y - o[0].y >= 20.0));
        // 物がなくても立つ
        assert_eq!(place(&mut [], 2, None, false, 20.0, 130.0, 240.0, false).len(), 2);
    }

    #[test]
    fn same_shape_at_any_resolution() {
        let o = Obi { far: 0.0, y: 60.0, right: true };
        let (a, b) = (shape(&o, 3, 400, 240, 2.0, 30.0), shape(&o, 3, 800, 480, 4.0, 30.0));
        let n = a.iter().filter(|&&b| b).count();
        assert!(n > 2000);
        let off = (0..a.len()).filter(|&i| a[i] != b[(i / 400 * 2) * 800 + i % 400 * 2]).count();
        assert!(off * 50 < n);
    }
}
