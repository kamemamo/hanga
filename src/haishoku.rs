//! 配色: 素材ごとに彫る版の組み合わせを、絵全体を見て決める。
//! 1 つずつ近い色を選ぶと、くすんだ色がみな同じ組み合わせに集まる。となり合う広い面が見分けられるように割り振る。

use crate::math::{lerp, smooth};
use std::collections::HashMap;

/// 絵に写っている素材
pub struct Iro {
    /// 線形の sRGB
    pub rgb: [f32; 3],
    /// 絵の中の広さ（平方 mm）
    pub area: f32,
    /// 手で選んだ版。これは変えない
    pub fixed: Option<u32>,
}

/// 目の感じ方に近い Oklab
pub fn lab(c: [f32; 3]) -> [f32; 3] {
    let c = c.map(|v| v.max(0.0));
    let m = |a: [f32; 3]| (a[0] * c[0] + a[1] * c[1] + a[2] * c[2]).cbrt();
    let (l, m, s) = (m([0.4122, 0.5363, 0.0515]), m([0.2119, 0.6807, 0.1074]), m([0.0883, 0.2817, 0.6300]));
    [0.2105 * l + 0.7936 * m - 0.0041 * s, 1.9780 * l - 2.4286 * m + 0.4506 * s, 0.0259 * l + 0.7828 * m - 0.8087 * s]
}

/// 色の違いの 2 乗。色みの違いは、明るさの違いより目立つので重くみる
pub fn gap2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + 3.0 * ((a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2))
}

/// くすんだ暗い場面を、版画の明るさとあざやかさへ引き上げる。もともと明るくあざやかなら、ほとんど変えない
fn lift(mats: &[Iro], k: f32) -> Vec<[f32; 3]> {
    let all: f32 = mats.iter().map(|m| m.area).sum::<f32>().max(1e-6);
    let mean = |f: &dyn Fn([f32; 3]) -> f32| mats.iter().map(|m| f(lab(m.rgb)) * m.area).sum::<f32>() / all;
    let up = (0.78 - mean(&|c| c[0])).clamp(0.0, 0.16) * k;
    let vivid = 1.0 + ((0.075 / mean(&|c| c[1].hypot(c[2])).max(1e-3)).clamp(1.0, 1.7) - 1.0) * k;
    mats.iter()
        .map(|m| {
            let c = lab(m.rgb);
            // 暗い物と、もともとあざやかな物は、そのままに近く
            let mid = smooth(0.35, 0.55, c[0]) * smooth(1.0, 0.85, c[0]) * smooth(0.15, 0.07, c[1].hypot(c[2]));
            let vivid = 1.0 + (vivid - 1.0) * smooth(0.15, 0.07, c[1].hypot(c[2]));
            [c[0] + up * mid, c[1] * vivid, c[2] * vivid]
        })
        .collect()
}

/// となり合う 2 つの素材が、摺り上がりでどれだけ見分けにくいか。0 なら十分に違う
fn clash(a: [f32; 3], b: [f32; 3], ta: [f32; 3], tb: [f32; 3]) -> f32 {
    let src = gap2(a, b).sqrt();
    // もとから同じ色の物は、同じ色でよい
    let must = smooth(0.05, 0.17, src);
    let near = (1.0 - gap2(ta, tb).sqrt() / 0.14).max(0.0);
    // 明るさの順が逆になるのも避ける
    let flip = if (a[0] - b[0]).abs() > 0.04 { (-(a[0] - b[0]).signum() * (ta[0] - tb[0]) / 0.25).clamp(0.0, 1.0) } else { 0.0 };
    must * (near * near + 0.5 * flip)
}

/// 色版 4 枚の色みが、どれだけそろっているか（0〜1）。藍摺りのように、みな同じ色なら 1
pub fn hitoiro(made: &[[f32; 3]; 16]) -> f32 {
    // 紙から見た色みの向き。ほとんど付かない版は数えない
    let to: Vec<(f32, f32)> = [1, 2, 4, 8]
        .iter()
        .map(|&s: &usize| (made[s][1] - made[0][1], made[s][2] - made[0][2]))
        .filter(|d| d.0.hypot(d.1) > 0.012)
        .map(|d| (d.0 / d.0.hypot(d.1), d.1 / d.0.hypot(d.1)))
        .collect();
    let least = to.iter().flat_map(|a| to.iter().map(move |b| a.0 * b.0 + a.1 * b.1)).fold(1.0, f32::min);
    smooth(0.6, 0.85, least)
}

/// 版の組み合わせで出せる色のうち、明るさが l の所の色みを、前後の 2 つから求める
fn iromi(made: &[[f32; 3]; 16], l: f32) -> [f32; 3] {
    let mut m = *made;
    m.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let k = m.partition_point(|c| c[0] < l).clamp(1, 15);
    let (a, b) = (m[k - 1], m[k]);
    let t = ((l - a[0]) / (b[0] - a[0]).max(1e-6)).clamp(0.0, 1.0);
    [l, lerp(a[1], b[1], t), lerp(a[2], b[2], t)]
}

/// 素材ごとの [もとの色を引き上げたもの, 版の組み合わせ]。
/// border は、となり合う素材の番号（小さい方が先）と、境目の長さ（mm）。k は強さで、0 なら 1 つずつ近い色を選ぶ
pub fn assign(mats: &[Iro], border: &HashMap<(u32, u32), f32>, table: &[[f32; 3]; 16], k: f32) -> Vec<([f32; 3], u32)> {
    let want = lift(mats, k);
    let made = table.map(lab);
    // 1 色の濃淡で摺るときは、色みを比べても意味がない。同じ明るさの、その絵具の色に置き換えて、明るさだけで選ぶ。
    // そのまま比べると、茶色や朱はどの藍とも色相が違うので、何も摺らない紙の白になってしまう
    let one = hitoiro(&made) * k.min(1.0);
    let goal: Vec<[f32; 3]> = want
        .iter()
        .map(|&c| {
            let t = iromi(&made, c[0]);
            [c[0], lerp(c[1], t[1], one), lerp(c[2], t[2], one)]
        })
        .collect();
    let own = |m: usize, s: u32| {
        let (c, t) = (goal[m], made[s as usize]);
        let (cc, ct) = (c[1].hypot(c[2]), t[1].hypot(t[2]));
        // くすんだ色の物に、派手な色を付けない。茶色が桃色になるような、色相のずれも避ける
        let over = (ct - cc - 0.03).max(0.0);
        let turn = cc * ct - c[1] * t[1] - c[2] * t[2];
        // 黄色い畳を青くするような、まるで違う色相は、うすい色でも選ばない
        let cos = 1.0 - turn / (cc * ct).max(1e-6);
        let wrong = smooth(0.03, 0.06, cc) * smooth(0.02, 0.05, ct) * (0.5 - cos).max(0.0);
        gap2(c, t) + k.min(1.0) * (4.0 * over * over + 8.0 * turn + 0.2 * wrong) + 0.0004 * s.count_ones() as f32
    };
    let best = |f: &dyn Fn(u32) -> f32| (0..16u32).min_by(|&x, &y| f(x).total_cmp(&f(y))).unwrap();
    let mut set: Vec<u32> = (0..mats.len()).map(|m| mats[m].fixed.unwrap_or_else(|| best(&|s| own(m, s)))).collect();
    if k > 0.0 {
        let mut round = vec![0.0f32; mats.len()];
        for (&(a, b), &l) in border {
            round[a as usize] += l;
            round[b as usize] += l;
        }
        let all: f32 = mats.iter().map(|m| m.area).sum::<f32>().max(1e-6);
        let wide: Vec<f32> = mats.iter().map(|m| (m.area / all).sqrt()).collect();
        // 境目の重さ: 短い方の回りのうち、どれだけが接しているか
        let mut pair: Vec<(usize, usize, f32)> = border
            .iter()
            .map(|(&(a, b), &l)| {
                let (a, b) = (a as usize, b as usize);
                (a, b, k * 0.08 * wide[a].min(wide[b]) * (l / round[a].min(round[b])).sqrt())
            })
            .filter(|p| p.2 > 1e-4)
            .collect();
        pair.sort_by_key(|p| (p.0, p.1));
        let mut near: Vec<Vec<(usize, f32)>> = vec![vec![]; mats.len()];
        for &(a, b, w) in &pair {
            near[a].push((b, w));
            near[b].push((a, w));
        }
        let c = |a: usize, sa: u32, b: usize, sb: u32| clash(want[a], want[b], made[sa as usize], made[sb as usize]);
        // skip との境目を除いた、素材 m を s で摺るときの悪さ
        let cost = |set: &[u32], m: usize, s: u32, skip: usize| {
            wide[m] * own(m, s) + near[m].iter().filter(|n| n.0 != skip).map(|&(n, w)| w * c(m, s, n, set[n])).sum::<f32>()
        };
        let pick = |m: usize| if let Some(f) = mats[m].fixed { f..f + 1 } else { 0..16 };
        for _ in 0..12 {
            let old = set.clone();
            for m in 0..mats.len() {
                set[m] = pick(m).min_by(|&x, &y| cost(&set, m, x, usize::MAX).total_cmp(&cost(&set, m, y, usize::MAX))).unwrap();
            }
            // 1 つずつでは抜けられない所は、となりどうしを一緒に替える
            for &(a, b, w) in &pair {
                let ca: Vec<f32> = (0..16).map(|s| cost(&set, a, s, b)).collect();
                let cb: Vec<f32> = (0..16).map(|s| cost(&set, b, s, a)).collect();
                let f = |x: u32, y: u32| ca[x as usize] + cb[y as usize] + w * c(a, x, b, y);
                let mut top = (f(set[a], set[b]) - 1e-6, set[a], set[b]);
                for x in pick(a) {
                    for y in pick(b) {
                        if f(x, y) < top.0 {
                            top = (f(x, y), x, y);
                        }
                    }
                }
                (set[a], set[b]) = (top.1, top.2);
            }
            if set == old {
                break;
            }
        }
    }
    goal.into_iter().zip(set).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brown_gets_ink_when_every_plate_is_blue() {
        // 藍 1 色を、濃さを変えて重ねる
        let paper = [0.90f32, 0.87, 0.77];
        let blue = |n: f32| [paper[0] * (-1.9 * n).exp(), paper[1] * (-0.9 * n).exp(), paper[2] * (-0.35 * n).exp()];
        let on = |s: usize| [0.55f32, 0.22, 0.28, 2.1].iter().enumerate().filter(|(p, _)| s >> p & 1 == 1).map(|x| x.1).sum::<f32>();
        let mut table: [[f32; 3]; 16] = std::array::from_fn(|s| blue(on(s)));
        let m = |rgb| Iro { rgb, area: 1000.0, fixed: None };
        let (brown, red, white) = ([0.16, 0.08, 0.05], [0.55, 0.08, 0.04], [0.90, 0.88, 0.85]);
        let of = |table: &[[f32; 3]; 16], c| assign(&[m(c)], &HashMap::new(), table, 1.0)[0].1;
        for c in [brown, red] {
            // 素材と近い明るさの藍になる
            let (s, want) = (of(&table, c), lift(&[m(c)], 1.0)[0][0]);
            assert_ne!(s, 0);
            assert!((lab(table[s as usize])[0] - want).abs() < 0.12);
        }
        assert_eq!(of(&table, white), 0);
        assert_eq!(hitoiro(&table.map(lab)), 1.0);
        // 朱の版が 1 枚でもあれば、色みで選ぶ
        table[2] = [0.70, 0.15, 0.06];
        assert_eq!(hitoiro(&table.map(lab)), 0.0);
        assert_eq!(of(&table, red), 2);
    }

    #[test]
    fn neighbors_become_distinct_but_twins_stay() {
        let mut table = [[0.0f32; 3]; 16];
        table[0] = [0.93, 0.91, 0.80];
        table[4] = [0.79, 0.55, 0.17];
        table[5] = [0.13, 0.21, 0.15];
        table[1] = [0.13, 0.34, 0.55];
        let m = |rgb, fixed| Iro { rgb, area: 1000.0, fixed };
        // 土と苔と、土と同じ色の乾いた土
        let mats = [m([0.25, 0.18, 0.13], None), m([0.14, 0.19, 0.05], None), m([0.25, 0.18, 0.13], None)];
        let border = HashMap::from([((0, 1), 300.0), ((0, 2), 300.0)]);
        let s: Vec<u32> = assign(&mats, &border, &table, 1.0).iter().map(|x| x.1).collect();
        assert_ne!(s[0], s[1]);
        assert_eq!(s[0], s[2]);
        // 手で選んだ版は変わらない
        let fixed = [m([0.25, 0.18, 0.13], Some(5)), m([0.14, 0.19, 0.05], None)];
        assert_eq!(assign(&fixed, &HashMap::from([((0, 1), 300.0)]), &table, 1.0)[0].1, 5);
    }
}
