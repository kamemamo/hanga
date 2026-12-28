//! 版木の古び: しまっておいた年月で、版木そのものが傷む。木目に沿った割れ、虫食い、縁の朽ち、板の面のはがれ。
//! 摺った枚数による減り（heri）とは別。傷は版木の決まった場所にあり、年月とともに、同じ場所から育つ。

use crate::carve::{Block, engrave};
use crate::math::*;
use crate::suri::{mokume, yamagata};
use rayon::prelude::*;

/// 傷 1 本の、紙の上での道すじ（mm）と太さ（mm）
type Kizu = (Vec<(f32, f32)>, Vec<f32>);

/// 割れ: 板の左右の端の木口から、木目に沿って伸びる。大きな割れが数本と、短いひびがたくさん
fn ware(wmm: f32, hmm: f32, p: u32, u: f32) -> Vec<Kizu> {
    let seed = 700 + 10 * p;
    let few = ((hmm / 38.0) as i32).max(3);
    let many = ((hmm / 9.0) as i32).max(6);
    (0..few + many)
        .filter_map(|k| {
            let r = |j: i32| hash(k, j, seed);
            let big = k < few;
            // 割れ始める時期は 1 本ずつ違う
            let at = if big { lerp(0.10, 0.65, k as f32 / few as f32) } else { lerp(0.05, 0.7, r(1)) };
            let e = smooth(at, at + 0.5, u);
            if e <= 0.0 {
                return None;
            }
            let long = e * if big { wmm * lerp(0.45, 1.15, r(2)) } else { lerp(6.0, 30.0, r(2)) };
            let thick = e.powf(0.6) * if big { lerp(0.9, 2.4, r(3)) } else { lerp(0.18, 0.45, r(3)) };
            let left = r(4) < 0.5;
            let y0 = r(5) * hmm;
            let n = (long / 0.4) as usize + 2;
            let edge = if left { 0.0 } else { wmm };
            Some(
                (0..n)
                    .map(|i| {
                        let d = i as f32 * long / (n - 1) as f32;
                        let x = if left { d } else { wmm - d };
                        let y = y0 + yamagata(edge, p) - yamagata(x, p) + 5.0 * (noise(d * 0.03, k as f32, seed + 1) - 0.5) + 0.7 * (noise(d * 0.5, k as f32, seed + 2) - 0.5);
                        ((x, y), thick * (1.0 - d / long).powf(0.6) * lerp(0.55, 1.35, noise(d * 0.35, k as f32, seed + 3)))
                    })
                    .unzip(),
            )
        })
        .collect()
}

/// 虫食い: 丸い穴から始まり、曲がりくねって進む溝
fn mushi(wmm: f32, hmm: f32, p: u32, u: f32) -> Vec<Kizu> {
    let seed = 740 + 10 * p;
    let n = (wmm * hmm / 1500.0) as i32;
    (0..n)
        .filter_map(|k| {
            let r = |j: i32| hash(k, j, seed);
            let (mut x, mut y) = (r(1) * wmm, r(2) * hmm);
            // 虫は、板の一部に集まる
            if fbm(x * 0.018, y * 0.018, seed + 1, 2) < 0.47 {
                return None;
            }
            let at = lerp(0.12, 0.8, r(3));
            let e = smooth(at, at + 0.45, u);
            if e <= 0.0 {
                return None;
            }
            let (mut a, thick) = (r(4) * std::f32::consts::TAU, lerp(0.5, 1.15, r(5)));
            let steps = (e * lerp(3.0, 30.0, r(6)) / 0.4) as i32 + 2;
            let mut o = (vec![(x, y)], vec![thick * 1.35 * e.sqrt()]);
            for i in 0..steps {
                // 木目に沿うほうへ少し戻すので、輪にはならない
                a += (noise(i as f32 * 0.11, k as f32, seed + 2) - 0.5) * 0.55 - 0.035 * (2.0 * a).sin();
                (x, y) = (x + 0.4 * a.cos(), y + 0.4 * a.sin());
                o.0.push((x, y));
                o.1.push(if i < 2 { thick * 1.35 * e.sqrt() } else { thick * lerp(0.75, 1.15, noise(i as f32 * 0.3, k as f32, seed + 3)) });
            }
            Some(o)
        })
        .collect()
}

/// 版 p を、古び u（0〜1）の分だけ傷める
pub fn furubi(b: &mut Block, p: usize, w: usize, h: usize, ppm: f32, u: f32) {
    if u <= 0.0 {
        return;
    }
    let p = p as u32;
    let (wmm, hmm) = (w as f32 / ppm, h as f32 / ppm);
    let mut nai = vec![0.0f32; w * h];
    for (line, wd) in ware(wmm, hmm, p, u).into_iter().chain(mushi(wmm, hmm, p, u)) {
        let line: Vec<_> = line.iter().map(|q| (q.0 * ppm, q.1 * ppm)).collect();
        let wd: Vec<_> = wd.iter().map(|t| t * ppm).collect();
        engrave(&mut nai, w, h, &line, &wd);
    }
    let seed = 780 + 10 * p;
    b.cut.par_iter_mut().zip(b.ink.par_iter_mut()).zip(&nai).enumerate().for_each(|(i, ((c, ink), &nai))| {
        if *c <= 0.0 {
            return;
        }
        let (x, y) = ((i % w) as f32 / ppm, (i / w) as f32 / ppm);
        let my = y + yamagata(x, p);
        // 傷の縁のささくれ。木目の向きに長い
        let sasa = 0.6 * noise(x * 0.9, my * 3.2, seed) + 0.4 * noise(x * 3.0, my * 7.0, seed + 1) - 0.5;
        // 縁の朽ち: 端から崩れる。左右の木口のほうが深く、角がいちばん早い
        let (ex, ey) = (x.min(wmm - x).max(0.0), y.min(hmm - y).max(0.0));
        // 木口は木目ごとに深さの違うささくれになり、上下の縁は長く薄く落ちる
        let (right, low) = ((x > wmm * 0.5) as u8 as f32 * 50.0, (y > hmm * 0.5) as u8 as f32 * 50.0);
        let koguchi = 17.0 * smooth(0.36, 0.74, fbm(right + ex * 0.02, my * 0.16, seed + 2, 5)) + 5.0 * noise(right + ex * 0.05, my * 1.1, seed + 4) - 1.5;
        let ue = 9.0 * smooth(0.34, 0.74, fbm(x * 0.035, low + ey * 0.05, seed + 5, 5));
        let sumi = 9.0 * (1.0 - (ex * ey).sqrt() / 22.0).max(0.0);
        let v = u.powf(1.4);
        let kuchi = smooth(0.25, -0.25, (ex - v * (koguchi + sumi)).min(ey - v * (ue + sumi)) - 1.6 * u * sasa);
        // はがれ: 板の面が、木目に沿って薄く落ちる
        let men = fbm(x * 0.014, my * 0.20, seed + 3, 4) + 0.13 * sasa;
        let to = lerp(0.88, 0.655, u.powf(0.8));
        let hagare = smooth(to - 0.006, to + 0.006, men);
        *c *= (1.0 - nai) * (1.0 - kuchi) * (1.0 - hagare);
        // 乾いてやせた板は、柔らかい夏目に絵具が乗らない
        *ink *= 1.0 - 0.45 * u * smooth(0.60, 0.32, mokume(x, y, p));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nokori(u: f32) -> Vec<f32> {
        let (w, h) = (900, 1200);
        let mut b = Block { cut: vec![1.0; w * h], ink: vec![1.0; w * h] };
        furubi(&mut b, 0, w, h, 5.0, u);
        b.cut
    }

    #[test]
    fn damage_grows_from_the_same_places() {
        let mean = |a: &[f32]| a.iter().sum::<f32>() / a.len() as f32;
        let all: Vec<_> = [0.0, 0.3, 0.6, 1.0].map(nokori).into();
        assert!(all[0].iter().all(|&c| c == 1.0));
        for k in all.windows(2) {
            assert!(mean(&k[1]) < mean(&k[0]) - 0.005, "{} {}", mean(&k[0]), mean(&k[1]));
            // いちど落ちた所は、戻らない（虫の溝の太さや、縁のわずかな揺れは除く）
            let back = k[0].iter().zip(&k[1]).filter(|(a, b)| **a < 0.1 && **b > 0.9).count();
            assert!(back * 2000 < k[0].len(), "{back}");
        }
        assert!(mean(&all[3]) > 0.45, "{}", mean(&all[3]));
    }
}
