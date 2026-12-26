//! 絵具: 波長ごとの吸収 K と散乱 S を持ち、下の色の上に薄く重ねる（クベルカ・ムンクの式）。
//! K と S の曲線は、顔料の色の特徴から手で作ったもので、測定値ではない。

use crate::math::smooth;

pub const B: usize = 16; // 400〜700 nm を 20 nm ごと
pub type Spec = [f32; B];

#[derive(Clone, Copy)]
pub struct Ink {
    pub k: Spec,
    pub s: Spec,
}

fn nm(i: usize) -> f32 {
    400.0 + 20.0 * i as f32
}
fn g(x: f32, c: f32, w: f32) -> f32 {
    (-0.5 * ((x - c) / w).powi(2)).exp()
}
fn mk(k: impl Fn(f32) -> f32, s: f32) -> Ink {
    Ink { k: std::array::from_fn(|i| k(nm(i))), s: [s; B] }
}

pub fn sumi() -> Ink {
    mk(|l| 3.6 + 0.5 * smooth(700.0, 400.0, l), 0.05)
}
/// ベロ藍。amount で薄藍と濃藍を作り分ける
pub fn ai(amount: f32) -> Ink {
    mk(move |l| amount * (0.21 + 1.10 * g(l, 680.0, 85.0) + 0.42 * g(l, 575.0, 50.0) + 0.26 * g(l, 400.0, 40.0)), 0.03)
}
pub fn beni(amount: f32) -> Ink {
    mk(move |l| amount * (0.05 + 1.00 * g(l, 525.0, 45.0) + 0.52 * g(l, 440.0, 48.0)), 0.03)
}
pub fn oudo(amount: f32) -> Ink {
    mk(move |l| amount * (0.11 + 0.70 * smooth(560.0, 430.0, l) + 0.12 * smooth(640.0, 560.0, l)), 0.10)
}
/// 灰（薄い墨）
pub fn usuzumi(amount: f32) -> Ink {
    mk(move |l| amount * (0.42 + 0.08 * smooth(700.0, 400.0, l)), 0.04)
}

/// 江戸の絵具。並びはアドオンの INKS と同じ。濃さ 1 が、ふつうに 1 回摺った量のめやす。
/// 吸収の山や、反射が立ち上がる波長は、それぞれの絵具で一般に知られた特徴に合わせた見積もりで、測定値ではない。
/// 染料（藍・露草・紅・蘇芳・鬱金・藤黄）は散乱が小さく、下の色と紙が透ける。
/// 鉱物の粉（丹・朱・紅殻・石黄・黄土・胡粉）は散乱が大きく、厚く摺ると下を隠す。
pub fn pigment(kind: u32, d: f32) -> Option<Ink> {
    // 波長 c を境に、短い側だけを吸う（黄・橙・赤の鉱物の形）
    let edge = |l: f32, c: f32, w: f32| 1.0 / (1.0 + ((l - c) / w).exp());
    Some(match kind {
        0 => sumi_d(d),
        1 => usuzumi(d),
        2 => ai(d),
        // 本藍（蓼藍）: 吸収の山は 660 nm。ベロ藍より灰みがあり、赤の端で反射が少し戻る
        3 => mk(move |l| d * (0.30 + 1.10 * g(l, 655.0, 55.0) + 0.66 * g(l, 580.0, 48.0) + 0.20 * g(l, 520.0, 40.0) + 0.20 * g(l, 400.0, 40.0)), 0.04),
        // 露草: 590 nm と 640 nm に山のある、紫がかった明るい青
        4 => mk(move |l| d * (0.05 + 0.85 * g(l, 592.0, 26.0) + 0.30 * g(l, 642.0, 20.0) + 0.45 * g(l, 548.0, 26.0)), 0.02),
        5 => beni(d),
        // 蘇芳: 540 nm を中心に広く吸う、紫みの赤
        6 => mk(move |l| d * (0.12 + 1.15 * g(l, 540.0, 40.0) + 0.50 * g(l, 440.0, 60.0)), 0.03),
        // 丹（鉛丹）: 565 nm で立ち上がる、明るい橙
        7 => mk(move |l| d * (0.03 + 1.9 * edge(l, 556.0, 9.0)), 0.55),
        // 朱（辰砂）: 590〜600 nm で急に立ち上がる赤
        8 => mk(move |l| d * (0.04 + 4.2 * edge(l, 590.0, 8.0) + 3.0 * edge(l, 480.0, 25.0)), 0.60),
        // 紅殻（酸化鉄）: 580 nm でゆるく立ち上がり、660 nm に浅い谷。暗い赤茶
        9 => mk(move |l| d * (0.26 + 1.9 * edge(l, 572.0, 14.0) + 2.6 * edge(l, 500.0, 25.0) + 0.14 * g(l, 660.0, 35.0)), 0.45),
        // 石黄（硫化砒素）: 490 nm あたりで立ち上がる、さえた黄
        10 => mk(move |l| d * (0.03 + 1.7 * edge(l, 496.0, 13.0) + 0.06 * edge(l, 560.0, 14.0)), 0.50),
        // 鬱金: 425 nm を中心に吸う、透けた黄
        11 => mk(move |l| d * (0.03 + 1.3 * g(l, 432.0, 44.0) + 0.10 * edge(l, 545.0, 14.0)), 0.02),
        // 藤黄: 鬱金より赤みのある、透けた黄
        12 => mk(move |l| d * (0.04 + 1.2 * edge(l, 498.0, 14.0) + 0.20 * edge(l, 560.0, 16.0)), 0.03),
        13 => oudo(d),
        // 胡粉: 貝殻の白
        14 => mk(move |_| d * 0.012, 1.1),
        _ => return None,
    }
    .scatter(kind, d))
}
impl Ink {
    /// 鉱物の粉は、濃く溶くほど散乱も増える
    fn scatter(mut self, kind: u32, d: f32) -> Ink {
        if matches!(kind, 7..=10 | 14) {
            self.s = self.s.map(|s| s * d);
        }
        self
    }
}
fn sumi_d(d: f32) -> Ink {
    let i = sumi();
    Ink { k: i.k.map(|k| k * d), s: i.s }
}

/// 生成りの和紙
pub fn washi() -> Spec {
    std::array::from_fn(|i| 0.80 + 0.13 * smooth(400.0, 580.0, nm(i)))
}

/// 反射率 rg の上に、厚さ x の絵具を重ねた反射率
pub fn lay(rg: f32, k: f32, s: f32, x: f32) -> f32 {
    if x < 1e-4 {
        return rg;
    }
    let a = 1.0 + k / s;
    let b = (a * a - 1.0).max(1e-8).sqrt();
    let c = 1.0 / (b * s * x).tanh();
    ((1.0 - rg * (a - b * c)) / (a - rg + b * c)).clamp(0.0, 1.0)
}

/// 反射率 → sRGB（ガンマ前）。どの波長も 1 の面がちょうど白になる
pub struct ToRgb([[f32; B]; 3]);
impl ToRgb {
    pub fn new() -> ToRgb {
        // 等色関数の近似（Wyman ほか 2013）
        let p = |x: f32, m: f32, a: f32, b: f32| (-0.5 * ((x - m) * if x < m { a } else { b }).powi(2)).exp();
        let mut t = [[0.0f32; B]; 3];
        let m = [[3.2406, -1.5372, -0.4986], [-0.9689, 1.8758, 0.0415], [0.0557, -0.2040, 1.0570f32]];
        for i in 0..B {
            let l = nm(i);
            let xyz = [
                0.362 * p(l, 442.0, 0.0624, 0.0374) + 1.056 * p(l, 599.8, 0.0264, 0.0323) - 0.065 * p(l, 501.1, 0.0490, 0.0382),
                0.821 * p(l, 568.8, 0.0213, 0.0247) + 0.286 * p(l, 530.9, 0.0613, 0.0322),
                1.217 * p(l, 437.0, 0.0845, 0.0278) + 0.681 * p(l, 459.0, 0.0385, 0.0725),
            ];
            for c in 0..3 {
                t[c][i] = (0..3).map(|j| m[c][j] * xyz[j]).sum();
            }
        }
        for c in t.iter_mut() {
            let s: f32 = c.iter().sum();
            c.iter_mut().for_each(|v| *v /= s);
        }
        ToRgb(t)
    }
    pub fn rgb(&self, r: &Spec) -> [f32; 3] {
        std::array::from_fn(|c| (0..B).map(|i| self.0[c][i] * r[i]).sum())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn white_is_white() {
        for c in ToRgb::new().rgb(&[1.0; B]) {
            assert!((c - 1.0).abs() < 1e-4);
        }
    }
    fn color(kind: u32, d: f32, under: Spec) -> [f32; 3] {
        let i = pigment(kind, d).unwrap();
        ToRgb::new().rgb(&std::array::from_fn(|b| lay(under[b], i.k[b], i.s[b], 1.0)))
    }
    #[test]
    fn pigments_have_their_hue() {
        let c = |k| color(k, 1.0, washi());
        for k in [2, 3, 4] {
            assert!(c(k)[2] > c(k)[0], "青 {k}: {:?}", c(k));
        }
        for k in [5, 6, 7, 8, 9] {
            assert!(c(k)[0] > c(k)[1] * 1.3 && c(k)[0] > c(k)[2] * 1.2, "赤 {k}: {:?}", c(k));
        }
        for k in [10, 11, 12, 13] {
            assert!(c(k)[0] > c(k)[2] * 1.3 && c(k)[1] > c(k)[2] * 1.2, "黄 {k}: {:?}", c(k));
        }
        // 丹は朱より黄みに、紅殻は朱より暗く
        assert!(c(7)[1] / c(7)[0] > c(8)[1] / c(8)[0] && c(9)[0] < c(8)[0]);
        // 色相の角度（青 240°、青緑 180°）。露草は、藍の 2 つより紫に寄る
        let hue = |c: [f32; 3]| (3f32.sqrt() * (c[1] - c[2])).atan2(2.0 * c[0] - c[1] - c[2]).to_degrees().rem_euclid(360.0);
        println!("色相 ベロ藍 {:.0} 本藍 {:.0} 露草 {:.0}", hue(c(2)), hue(c(3)), hue(c(4)));
        assert!(hue(c(4)) > hue(c(3)) + 3.0 && hue(c(4)) > hue(c(2)) + 3.0);
        assert!(pigment(15, 1.0).is_none());
    }
    #[test]
    fn minerals_cover_and_dyes_show_through() {
        // 墨の上に重ねたとき、胡粉と石黄は明るくなり、染料はほとんど変わらない
        let ink = pigment(0, 0.6).unwrap();
        let dark: Spec = std::array::from_fn(|b| lay(washi()[b], ink.k[b], ink.s[b], 1.0));
        let base = ToRgb::new().rgb(&dark)[1];
        assert!(color(14, 2.0, dark)[1] > base + 0.25 && color(10, 2.0, dark)[1] > base + 0.1);
        assert!((color(11, 2.0, dark)[1] - base).abs() < 0.05);
    }
    #[test]
    fn layers_add_up() {
        // 同じ絵具を 2 回に分けて重ねても、1 回で厚く重ねても同じ
        let i = oudo(1.0);
        for b in 0..B {
            let once = lay(0.9, i.k[b], i.s[b], 0.8);
            let twice = lay(lay(0.9, i.k[b], i.s[b], 0.3), i.k[b], i.s[b], 0.5);
            assert!((once - twice).abs() < 1e-3, "{once} {twice}");
        }
    }
    #[test]
    fn thick_ink_hides_paper() {
        // 厚く重ねれば、下の色によらない値 1 + K/S - sqrt((K/S)² + 2K/S) になる
        let q = 0.5f32;
        let inf = 1.0 + q - (q * q + 2.0 * q).sqrt();
        assert!((lay(0.0, 0.5, 1.0, 50.0) - inf).abs() < 1e-3 && (lay(1.0, 0.5, 1.0, 50.0) - inf).abs() < 1e-3);
    }
    #[test]
    fn indigo_over_ochre_is_green() {
        let (y, a) = (oudo(1.0), ai(1.0));
        let r: Spec = std::array::from_fn(|b| lay(lay(washi()[b], y.k[b], y.s[b], 1.0), a.k[b], a.s[b], 1.0));
        let c = ToRgb::new().rgb(&r);
        assert!(c[1] > c[0] && c[1] > c[2], "{c:?}");
    }
}
