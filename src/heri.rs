//! 版木の減り: 同じ版木で何枚も摺ると、細い山から欠け、角が丸まって線が太り、柔らかい木目がへこむ。
//! 絵ではなく版を変えるので、傷は版木の決まった場所に付き、枚数とともに育つ。

use crate::carve::{Block, KEY, blur};
use crate::math::*;
use crate::suri::mokume;
use rayon::prelude::*;

/// n 枚目を摺るときの傷み（0〜1）。1 枚目で 0、1 万枚で 1。初めの数百枚はゆっくり
pub fn itami(n: f32) -> f32 {
    ((1.0 + (n - 1.0).max(0.0) / 200.0).ln() / (1.0f32 + 9999.0 / 200.0).ln()).min(1.0)
}

/// 版 p を、傷み u の分だけ減らす
pub fn herasu(b: &mut Block, p: usize, w: usize, h: usize, ppm: f32, u: f32) {
    if u <= 0.0 {
        return;
    }
    let seed = 400 + 10 * p as u32;
    // まわりにどれだけ山が残っているか。細い山や離れた山は、力が集まって早く傷む
    let ate = blur(&b.cut, w, h, 0.50 * ppm);
    // 角の丸まり: 肩に絵具が回って線は太り、狭いすき間は埋まる
    let maru = blur(&b.cut, w, h, lerp(0.05, 0.13, u) * ppm);
    let futoru = if p == KEY { 0.17 } else { 0.10 } * u;
    let kiku = (u * 6.0).min(1.0);
    b.cut.par_iter_mut().zip(b.ink.par_iter_mut()).enumerate().for_each(|(i, (c, ink))| {
        if maru[i] <= 0.001 {
            return;
        }
        let (x, y) = ((i % w) as f32 / ppm, (i / w) as f32 / ppm);
        let mid = 0.46 - futoru;
        let mut k = lerp(*c, smooth(mid - 0.14, mid + 0.14, maru[i]), kiku);
        let me = mokume(x, y, p as u32);
        // 欠け: 場所ごとの丈夫さを、傷みが上回ると落ちる。木目に沿って少し横に長い
        let yowai = 1.0 - smooth(0.12, 0.75, ate[i]);
        // 大小の傷を混ぜる。同じ大きさだけだと、線が破線に見える
        let mut kizu = 0.42 * noise(x * 0.23 + 0.11 * y, y * 0.37, seed) + 0.33 * noise(x * 0.83 - 0.31 * y, y * 1.27, seed + 1) + 0.25 * noise(x * 2.9, y * 4.1, seed + 4);
        // 傷みは一様でなく、よく当たる所に集まる
        kizu += 0.75 * (fbm(x * 0.021, y * 0.027, seed + 2, 3) - 0.42);
        // いちばん弱い所も、彫りたてでは欠けない。弱い順は変えずに、0 より上へ収める
        if kizu < 0.15 {
            kizu = 0.03 + 0.12 * ((kizu - 0.15) / 0.12).exp();
        }
        let ochiru = u * (0.10 + 0.26 * yowai) + 0.05 * u * (0.5 - me);
        k *= smooth(ochiru - 0.025, ochiru + 0.025, kizu);
        // すり減り: 柔らかい夏目がへこみ、広い面にも絵具の乗らない筋ができる
        let heko = smooth(0.62, 0.30, me) * smooth(0.30, 0.65, fbm(x * 0.03, y * 0.05, seed + 3, 3));
        *ink *= 1.0 - u * if p == KEY { 0.45 } else { 0.55 } * heko;
        *c = k;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 左に細い線、右に広い面
    fn ban(n: f32) -> (f32, f32) {
        let (w, h, ppm) = (600, 600, 10.0);
        let cut = (0..w * h).map(|i| ((i % w) % 30 < 3 && i % w < 300 || i % w >= 320) as u8 as f32).collect();
        let mut b = Block { cut, ink: vec![1.0; w * h] };
        herasu(&mut b, KEY, w, h, ppm, itami(n));
        // 線の真ん中と、面の内側に残った割合
        let on = |f: &dyn Fn(usize) -> bool| {
            let v: Vec<f32> = (0..w * h).filter(|&i| f(i % w)).map(|i| b.cut[i]).collect();
            v.iter().sum::<f32>() / v.len() as f32
        };
        (on(&|x| x < 300 && x % 30 == 1), on(&|x| x > 340 && x < 580))
    }

    #[test]
    fn the_first_print_is_untouched_and_thin_lines_break_first() {
        assert_eq!(itami(1.0), 0.0);
        assert_eq!(ban(1.0), (1.0, 1.0));
        let (a, b) = (ban(1000.0), ban(10000.0));
        assert!(a.0 > b.0 && b.0 < 0.95 && b.0 > 0.3, "{a:?} {b:?}");
        assert!(b.1 > b.0 + 0.05, "{b:?}");
    }
    #[test]
    fn a_wide_face_has_no_chips_on_the_second_print() {
        let (w, h, ppm) = (1500, 1000, 4.0);
        let kake = |n: f32| {
            let mut b = Block { cut: vec![1.0; w * h], ink: vec![1.0; w * h] };
            herasu(&mut b, 3, w, h, ppm, itami(n));
            b.cut.iter().filter(|&&c| c < 0.9).count()
        };
        assert_eq!(kake(2.0), 0);
        let (a, b) = (kake(1000.0), kake(10000.0));
        assert!(b > a && b > 100 && b < w * h / 20, "{a} {b}");
    }
}
