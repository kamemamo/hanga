//! Blender から渡された場面を描く。
//! 色版の組み合わせは、素材の色にいちばん近く摺れるものを 16 通りから選ぶ。陰は、さらに版を重ねて付ける。

use crate::carve::*;
use crate::haishoku::{assign, gap2, hitoiro, lab, Iro};
use crate::ink::*;
use crate::math::*;
use crate::scene::Stroke;
use crate::suri::*;
use crate::svg::{Kami, Svg};
use crate::view::{Cam, View};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

struct Rd {
    b: Vec<u8>,
    i: usize,
}
impl Rd {
    fn u(&mut self) -> Result<u32, String> {
        let s = self.b.get(self.i..self.i + 4).ok_or("場面のファイルが途中で切れています")?;
        self.i += 4;
        Ok(u32::from_le_bytes(s.try_into().unwrap()))
    }
    fn f(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u()?))
    }
    fn fs<const N: usize>(&mut self) -> Result<[f32; N], String> {
        let mut a = [0.0; N];
        for v in a.iter_mut() {
            *v = self.f()?;
        }
        Ok(a)
    }
    /// 4 バイトの値を n 個
    fn arr(&mut self, n: usize) -> Result<Vec<u32>, String> {
        let s = n.checked_mul(4).and_then(|k| self.b.get(self.i..self.i.checked_add(k)?)).ok_or("場面のファイルが途中で切れています")?;
        self.i += n * 4;
        Ok(s.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect())
    }
}

struct Material {
    rgb: [f32; 3],
    /// 手で選んだ版（ビット 0 が色版 1）。None なら色から選ぶ
    plates: Option<u32>,
    line: bool,
    shade: bool,
    /// 0 なし、1 上が濃い、2 下が濃い、3 自動
    bokashi: u32,
    /// すぐ裏の物を透かすか。0 透かさない、1 透かす、2 平らで広い物（障子紙など）だけ透かす
    sukeru: u32,
    /// 面の丸みに沿う線。0 なし、1 形に沿う、2 軸を巻く、3 自動（遠くの大きな物に、形に沿う線）
    horisen: u32,
    /// 自分で光る強さ（白黒の木版だけで使う）
    hikaru: f32,
    /// 白黒の木版で使う刀。0 自動、1 丸刀、2 三角刀、3 平刀
    katana: u32,
    /// 白黒の木版の質感。0 線、1 葉、2 木肌、3 石、4 針葉
    shitsu: u32,
    /// 波を彫る水面
    nami: Option<crate::nami::Set>,
}

/// 版の組み合わせごとの、摺り上がりの色（線形の sRGB）。彫る版は摺る力では変わらないので、ふつうの力（1）で比べる
fn combos(inks: &[Ink; N], order: &[usize; N]) -> [[f32; 3]; 16] {
    let t = ToRgb::new();
    std::array::from_fn(|m| kasaneru(&t, inks, order, std::array::from_fn(|p| if p != KEY { (m >> (p - 1) & 1) as f32 } else { 0.0 })))
}

/// 版ごとの絵具の量 x で摺り重ねた色（線形の sRGB）
fn kasaneru(t: &ToRgb, inks: &[Ink; N], order: &[usize; N], x: [f32; N]) -> [f32; 3] {
    let mut s = washi();
    for &p in order {
        s = std::array::from_fn(|b| lay(s[b], inks[p].k[b], inks[p].s[b], x[p]));
    }
    t.rgb(&s)
}

/// 薄い地潰し。紙の白と、いちばん薄い色版の間には出せる色がないので、薄い色は紙の白か、濃すぎる色になってしまう。
/// 壁のような広い面では、絵具を薄くして摺る。選ばれていた版の組み合わせ s と、目標の色 c（Oklab）、もとの明るさ l、
/// 絵の中の広さの割合 wide から、版ごとの絵具の量を返す。ふつうに摺ればよいなら None。
/// 肌・砂・畳のような暖かい薄い色は、紙の色で代えられるので摺らない
fn usuku(s: u32, c: [f32; 3], l: f32, wide: f32, inks: &[Ink; N], order: &[usize; N]) -> Option<[f32; N]> {
    // 濃い版（色版 4）は、薄くしても色版 1 と変わらないので使わない
    if s >> (KOI - 1) & 1 == 1 || wide < 0.18 {
        return None;
    }
    let t = ToRgb::new();
    let moto: [f32; N] = std::array::from_fn(|p| if p != KEY { (s >> (p - 1) & 1) as f32 } else { 0.0 });
    let (paper, made) = (lab(t.rgb(&washi())), lab(kasaneru(&t, inks, order, moto)));
    let (cc, cp) = (c[1].hypot(c[2]), paper[1].hypot(paper[2]));
    let cos = (c[1] * paper[1] + c[2] * paper[2]) / (cc * cp).max(1e-6);
    let warm = smooth(0.5, 0.8, cos) * smooth(0.01, 0.03, cc);
    let off = if s == 0 { smooth(0.05, 0.10, gap2(c, paper).sqrt()) } else { smooth(0.07, 0.12, c[0] - made[0]) * smooth(0.68, 0.76, l) };
    // 広さや色の境で急に変わらないように、少しずつ近づける
    let k = smooth(0.18, 0.32, wide) * off * (1.0 - warm);
    if k < 0.05 {
        return None;
    }
    let mut best = (f32::MAX, moto);
    for n in 1..13u32.pow(3) {
        let mut x = [0.0; N];
        (x[USU], x[BENI], x[KI]) = ((n % 13) as f32 * 0.08, (n / 13 % 13) as f32 * 0.08, (n / 169) as f32 * 0.08);
        let d = gap2(c, lab(kasaneru(&t, inks, order, x))) + 0.0004 * x.iter().filter(|&&x| x > 0.0).count() as f32;
        if d < best.0 {
            best = (d, x);
        }
    }
    Some(std::array::from_fn(|p| lerp(moto[p], best.1[p], k)))
}

/// 色（Oklab）にいちばん近く摺れる組み合わせ。must の版は必ず使う
fn nearest(c: [f32; 3], table: &[[f32; 3]; 16], must: u32) -> u32 {
    let d = |m: u32| gap2(c, lab(table[m as usize])) + 0.0004 * m.count_ones() as f32;
    (0..16u32).filter(|m| m & must == must).min_by(|&x, &y| d(x).total_cmp(&d(y))).unwrap()
}

/// 自動のぼかしの付け方
#[derive(Clone, Copy, PartialEq)]
enum Boka {
    Off,
    /// 地面。色版 1 を、手前（絵の下）へ濃くする
    Ground,
    /// 遠くの大きな物。裾を薄くして、かすませる
    Far,
}

struct BlenderPlan<'a> {
    v: &'a View,
    /// 画素 → 素材（空は u32::MAX）
    mat: Vec<u32>,
    dark: Vec<bool>,
    /// 落ちる影（陰も含む）。彫らないときは空
    shadow: Vec<bool>,
    /// 墨の線 1 本で彫る、細い物
    bar: &'a [bool],
    mats: &'a [Material],
    /// 素材ごとの [明るい所の版, 陰の版]
    set: Vec<[u32; 2]>,
    /// 薄い地潰しの素材の、版ごとの絵具の量
    usui: Vec<Option<[f32; N]>>,
    /// 素材ごとの、絵の中の上端と下端（mm）
    span: Vec<(f32, f32)>,
    /// 素材ごとの、自動のぼかし
    auto: Vec<Boka>,
    /// 自動のぼかしの強さ
    boka: f32,
    /// 地面の写る上端（mm）
    ground: f32,
    sky: u32,
    line: f32,
    power: f32,
    /// 線の太さの基準にする距離
    near: f32,
    /// 霞の素材の番号と、霞の前に出ている画素。霞がなければ空
    kasumi: (u32, Vec<bool>),
    /// 輪郭を彫る物と彫らない物が、長く接している面の組（ラベルの小さい順）
    mizugiwa: HashSet<(u32, u32)>,
}

impl BlenderPlan<'_> {
    /// 輪郭を彫る物と彫らない物が接した境目で、a の側が手前か。そうでない境目では None
    fn sessuru(&self, a: usize, b: usize, da: usize, db: usize) -> Option<bool> {
        let (v, ma, mb) = (self.v, self.mat[a], self.mat[b]);
        if ma == mb || [ma, mb].iter().any(|&m| m == u32::MAX || m == self.kasumi.0) || self.mats[ma as usize].line == self.mats[mb as usize].line {
            return None;
        }
        let fall = |i: usize, j: usize| if v.label[i] == v.label[j] { v.inv[i] - v.inv[j] } else { 0.0 };
        temae(v.inv[a] - v.inv[b], fall(a, da), fall(b, db))
    }

    /// 長く接している面の組を探す。短い所は線が切れても目に付かず、直すとほかの線の揺らぎまで変わるので、そのままにする
    fn nagaku_sessuru(&self) -> HashSet<(u32, u32)> {
        /// この長さ（mm）から
        const NAGASA: f32 = 20.0;
        let (v, w, h) = (self.v, self.v.w, self.v.h);
        let mut n: HashMap<(u32, u32), u32> = HashMap::new();
        for b in 0..w * h {
            for (ok, d, saki) in [(b % w > 0, 1, b % w + 1 < w), (b >= w, w, b + w < w * h)] {
                if !ok || self.mat[b] == self.mat[b - d] {
                    continue;
                }
                let a = b - d;
                let da = if d == 1 && a % w == 0 || a < d { a } else { a - d };
                if self.sessuru(a, b, da, if saki { b + d } else { b }).is_some() {
                    *n.entry((v.label[a].min(v.label[b]), v.label[a].max(v.label[b]))).or_default() += 1;
                }
            }
        }
        n.into_iter().filter(|x| x.1 as f32 >= NAGASA * v.ppm).map(|x| x.0).collect()
    }

    /// 画素 i を彫る版の組み合わせと、影のために重ねた版（なければ 0）
    fn mask(&self, i: usize) -> (u32, usize) {
        let m = self.mat[i] as usize;
        let [a, b] = self.set[m];
        if !self.shadow.get(i).is_some_and(|&s| s && self.mats[m].shade) {
            return (if self.dark[i] { b } else { a }, 0);
        }
        // 薄い地潰しの上の影は、紙の白の上と同じに摺る
        if self.usui[m].is_some_and(|x| x[USU] < 0.5) {
            return (a | 1 << (USU - 1), USU);
        }
        // 影は、どの色の上にも同じ藍を 1 枚重ねる。下の色が透けるので、影の中でも物が見分けられる。
        // 色版 1 をもう使っている所と、手前へぼかす地面には、濃い色版 4 を薄く付ける
        let p = if a >> (USU - 1) & 1 == 0 && self.auto[m] != Boka::Ground { USU } else { KOI };
        (a | 1 << (p - 1), if a >> (p - 1) & 1 == 0 { p } else { 0 })
    }
    /// 遠くの大きな物が、絵の高さ y（mm）でどれだけかすむか
    fn haze(&self, m: u32, y: f32) -> f32 {
        let (a, b) = self.span[m as usize];
        smooth(0.25, 1.0, (y - a) / (b - a).max(1e-3))
    }
}

impl Plan for BlenderPlan<'_> {
    fn on(&self, p: usize, i: usize) -> bool {
        match self.mat[i] {
            u32::MAX => match self.sky {
                0 => false,
                1 => p != KI,
                2 => p == USU || p == KOI,
                _ => p == USU || p == KOI,
            },
            // 地面の手前のぼかしは、もとの版になくても色版 1 で付ける
            m => self.mask(i).0 >> (p - 1) & 1 == 1 || p == USU && self.auto[m as usize] == Boka::Ground,
        }
    }
    fn ink(&self, p: usize, i: usize) -> f32 {
        let v = self.v;
        let y = (i / v.w) as f32 / v.ppm;
        let m = self.mat[i];
        if m == u32::MAX {
            let u = y / v.horizon; // 絵の上端が 0、地平線が 1
            return match (self.sky, p) {
                (1, USU) => smooth(0.70, 0.10, u) * 0.9,
                (1, BENI) => smooth(0.48, 0.98, u) * 0.62,
                (2, USU) => smooth(0.95, 0.15, u) * 0.85,
                (3, USU) => 1.0,
                (3, KOI) => lerp(0.30, 1.0, smooth(1.0, 0.0, u)),
                _ => smooth(0.19, 0.01, u), // 一文字ぼかし
            };
        }
        let (mask, over) = self.mask(i);
        if over == p {
            return if p == KOI { 0.30 } else { 0.85 };
        }
        let (a, b) = self.span[m as usize];
        let t = (y - a) / (b - a).max(1e-3);
        // 物の裏側の陰は、別の版の組み合わせなので薄くしない
        let ura = self.mats[m as usize].shade && self.dark[i] && over == 0;
        let koi = self.usui[m as usize].filter(|_| !ura).map_or(1.0, |x| x[p]);
        koi * match self.mats[m as usize].bokashi {
            1 => smooth(0.95, 0.0, t) * 0.92 + 0.08,
            2 => smooth(0.05, 1.0, t) * 0.92 + 0.08,
            _ => match self.auto[m as usize] {
                Boka::Ground if p == USU => {
                    // 1 枚の版の上で、地面ぜんたいを一度にぼかす
                    let hmm = v.h as f32 / v.ppm;
                    let u = smooth(lerp(self.ground, hmm, 0.25), hmm, y);
                    if mask >> (p - 1) & 1 == 1 {
                        1.0 - self.boka * 0.6 * (1.0 - u)
                    } else {
                        self.boka * 0.8 * u
                    }
                }
                Boka::Far => 1.0 - self.boka * 0.75 * self.haze(m, y),
                _ => 1.0,
            },
        }
    }
    fn line(&self, a: usize, b: usize, da: usize, db: usize) -> f32 {
        let v = self.v;
        let (ma, mb) = (self.mat[a], self.mat[b]);
        // 細い物は、それ自体が線になる。手前の物に隠れる所だけは、手前の輪郭を彫る
        if self.bar[a] && self.bar[b] || self.bar[if v.inv[a] >= v.inv[b] { a } else { b }] {
            return 0.0;
        }
        if ma == u32::MAX && mb == u32::MAX {
            return 0.0;
        }
        let has = |m: u32| m != u32::MAX && self.mats[m as usize].line;
        // 手前の物の設定に従う
        let front = if v.inv[a] >= v.inv[b] { ma } else { mb };
        // 霞の縁には線を彫らず、霞の前に出た物の輪郭だけを彫る
        let veil = (ma == self.kasumi.0) != (mb == self.kasumi.0);
        let front = if veil {
            let (o, m) = if ma == self.kasumi.0 { (b, mb) } else { (a, ma) };
            if !self.kasumi.1[o] {
                return 0.0;
            }
            m
        } else {
            front
        };
        // 水ぎわのように、2 つの面が長く接している所では、画素の刻みで前後が入れ替わる。線が点々に切れないように、傾きで決める
        let front = match self.sessuru(a, b, da, db) {
            Some(f) if self.mizugiwa.contains(&(v.label[a].min(v.label[b]), v.label[a].max(v.label[b]))) => if f { ma } else { mb },
            _ => front,
        };
        if !has(front) {
            return 0.0;
        }
        let sky = ma == u32::MAX || mb == u32::MAX;
        // 平らな面では、画面の上の inv の差がどこでも同じ。隣の差より大きく跳んだ所だけが段差
        let step = (v.inv[a] - v.inv[b]).abs() - (v.inv[a] - v.inv[da]).abs().max((v.inv[b] - v.inv[db]).abs());
        let n = v.inv[a].max(v.inv[b]);
        let d = v.dist(if v.inv[a] >= v.inv[b] { a } else { b });
        let jump = sky || veil || if v.cam.persp { step > n * 0.025 } else { step > self.near * 0.017 };
        if v.label[a] == v.label[b] && !jump {
            return 0.0;
        }
        let far = if v.cam.persp { (self.near / d.max(1e-6)).powf(0.4).clamp(0.38, 1.15) } else { 1.0 };
        // 波の峰の線は、奥へ行くほど細くして消す
        let far = if ma == mb && v.cam.persp && self.mats[ma as usize].nami.is_some() { far * smooth(0.10, 0.45, self.near / d.max(1e-6)) } else { far };
        // かすむ所では、線も細く消えていく
        let far = if self.auto[front as usize] == Boka::Far {
            far * (1.0 - self.boka * 0.9 * self.haze(front, (a / v.w) as f32 / v.ppm)) * if jump { 1.0 } else { 1.0 - 0.6 * self.boka }
        } else {
            far
        };
        // 抑揚を強くするほど、輪郭と内側の線の差も広げる
        self.line * far * if jump { 0.42 + 0.34 * self.power } else { 0.24 + 0.04 * self.power }
    }
}

/// 形。プレビューでは、視点が変わっても使い回す
pub struct Geometry {
    pos: Vec<u32>,
    nor: Vec<u32>,
    tm: Vec<u32>,
    to: Vec<u32>,
    strokes: Vec<Vec<V3>>,
    /// 折れ目の角度と、その角度で分けた面
    parts: Option<(f32, Vec<u32>)>,
    /// 光をさえぎる物を探す木（白黒の木版だけで使う）と、作ったときに外した雨の三角形
    ki: Option<(Vec<bool>, crate::shiro::Ki)>,
}

/// 輪郭を彫らない素材の、まっすぐで細長い小片がばらばらに集まった物は、雨とみなす。長さが太さの何倍からか
const AME: f32 = 40.0;

/// 面で作った雨を探す。答えは、三角形ごとに雨かどうかと、1 本ごとの両端と太さ
fn ame(pos: &[u32], to: &[u32], ok: impl Fn(usize) -> bool) -> (Vec<bool>, Vec<(V3, V3, f32)>) {
    let (mut mask, mut ito) = (vec![false; to.len()], vec![]);
    let mut a = 0;
    while a < to.len() {
        let b = a + to[a..].iter().take_while(|&&t| t == to[a]).count();
        let of: Vec<usize> = (a..b).filter(|&t| ok(t)).collect();
        a = b;
        // 角を共にする三角形を、1 つの小片にまとめる
        let mut oya: Vec<usize> = (0..of.len()).collect();
        fn ne(oya: &mut [usize], mut i: usize) -> usize {
            while oya[i] != i {
                oya[i] = oya[oya[i]];
                i = oya[i];
            }
            i
        }
        let mut kado: HashMap<[u32; 3], usize> = HashMap::new();
        for (i, &t) in of.iter().enumerate() {
            for k in 0..3 {
                let j = *kado.entry(std::array::from_fn(|c| pos[t * 9 + k * 3 + c])).or_insert(i);
                let (x, y) = (ne(&mut oya, i), ne(&mut oya, j));
                oya[x] = y;
            }
        }
        let mut kohen: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
        for (i, &t) in of.iter().enumerate() {
            kohen.entry(ne(&mut oya, i)).or_default().push(t);
        }
        let kazu = kohen.len();
        let mut hosoi: Vec<(Vec<usize>, (V3, V3, f32))> = kohen
            .into_values()
            .filter_map(|ts| {
                let p: Vec<V3> = ts.iter().flat_map(|&t| (0..3).map(move |k| t * 9 + k * 3)).map(|i| pt(pos, i)).collect();
                let tooi = |q: V3| p.iter().copied().max_by(|x, y| (*x - q).len().total_cmp(&(*y - q).len())).unwrap();
                let s = tooi(p[0]);
                let e = tooi(s);
                let d = (e - s).unit();
                let hutosa = 2.0 * p.iter().map(|&q| (q - s - d * (q - s).dot(d)).len()).fold(0.0, f32::max);
                ((e - s).len() > hutosa * AME * 0.5).then_some((ts, (s, e, hutosa)))
            })
            .collect();
        // 1 本だけの竿や針金は、雨ではない
        let nagai = |(s, e, hutosa): &(V3, V3, f32)| (*e - *s).len() > hutosa * AME;
        if hosoi.iter().filter(|h| nagai(&h.1)).count() < 8 {
            continue;
        }
        // 長さのばらつく雨では、短めの粒だけが影を落として混ざらないように、ほとんどが半分の長さを超える物なら、まとめて雨とみなす
        if hosoi.len() * 10 < kazu * 9 {
            hosoi.retain(|h| nagai(&h.1));
        }
        for (ts, i) in hosoi {
            ts.into_iter().for_each(|t| mask[t] = true);
            ito.push(i);
        }
    }
    (mask, ito)
}

/// 境目で接した 2 つの面が、どちらも奥へ引いているとき、前の面が手前か。そうでない所では None。
/// gap は前の画素と後の画素の inv の差、a と b は、境目から 1 画素離れるごとに inv が減る量
fn temae(gap: f32, a: f32, b: f32) -> Option<bool> {
    (a > 0.0 && b > 0.0 && gap.abs() <= a.max(b)).then_some(a < b)
}

/// まとめた面の跡 ato の奥行きを、まとめた先の面でつなぐ。奥行きの逆数は、平らな面なら画面の上でまっすぐ変わるので、
/// 縦と横それぞれで、両側の値の間を直線で結ぶ
fn umeru(ato: &[bool], label: &[u32], w: usize, inv: &mut [f32]) {
    let h = ato.len() / w;
    // i から d の向きに進み、跡を抜けた先が同じ面なら、その画素と歩数
    let saki = |i: usize, dx: isize, dy: isize| {
        let (mut x, mut y, mut n) = ((i % w) as isize, (i / w) as isize, 0);
        loop {
            (x, y, n) = (x + dx, y + dy, n + 1);
            if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
                return None;
            }
            let j = y as usize * w + x as usize;
            if label[j] != label[i] {
                return None;
            }
            if !ato[j] {
                return Some((j, n as f32));
            }
        }
    };
    for i in (0..ato.len()).filter(|&i| ato[i]) {
        let (l, r, u, d) = (saki(i, -1, 0), saki(i, 1, 0), saki(i, 0, -1), saki(i, 0, 1));
        let naka: Vec<((usize, f32), (usize, f32))> = [(l, r), (u, d)].into_iter().filter_map(|(a, b)| a.zip(b)).collect();
        let Some((j, _)) = [l, r, u, d].into_iter().flatten().min_by(|a, b| a.1.total_cmp(&b.1)) else {
            continue;
        };
        inv[i] = if naka.is_empty() { inv[j] } else { naka.iter().map(|&((p, m), (q, n))| (inv[p] * n + inv[q] * m) / (m + n)).sum::<f32>() / naka.len() as f32 };
    }
}

/// 素材ごとの、上を向いた度合いと距離の平均。すき間の空をまとめた画素は、素材だけがあって奥行きは空のままなので、数えない。
/// 数えると、すぐ手前の顔も「遠くの山」になってしまう
fn heikin(v: &View, mat: &[u32], face: &[u32], rise: &[f32], n: usize) -> Vec<(f32, f32)> {
    let mut sum = vec![(0.0f32, 0.0f32, 0.0f32); n];
    for i in (0..mat.len()).filter(|&i| mat[i] != u32::MAX && face[i] != u32::MAX) {
        let s = &mut sum[mat[i] as usize];
        *s = (s.0 + rise[i], s.1 + v.dist(i), s.2 + 1.0);
    }
    sum.iter().map(|s| (s.0 / s.2.max(1.0), s.1 / s.2.max(1.0))).collect()
}

fn pt(a: &[u32], i: usize) -> V3 {
    v3(f32::from_bits(a[i]), f32::from_bits(a[i + 1]), f32::from_bits(a[i + 2]))
}

impl Geometry {
    fn read(r: &mut Rd) -> Result<Geometry, String> {
        let nt = r.u()? as usize;
        let (pos, nor, tm, to) = (r.arr(nt * 9)?, r.arr(nt * 9)?, r.arr(nt)?, r.arr(nt)?);
        let mut strokes = vec![];
        for _ in 0..r.u()? {
            let n = r.u()? as usize;
            let a = r.arr(n * 3)?;
            strokes.push((0..n).map(|i| pt(&a, i * 3)).collect());
        }
        Ok(Geometry { pos, nor, tm, to, strokes, parts: None, ki: None })
    }
}

fn open(path: &str) -> Result<Rd, String> {
    Ok(Rd { b: std::fs::read(path).map_err(|e| format!("{path}: {e}"))?, i: 0 })
}

/// F12: 条件と形を続けて書いた 1 つのファイルを描く
pub fn run(input: &str, output: &str, dir: Option<&str>, svg: Option<&str>) -> Result<(), String> {
    draw(&mut open(input)?, None, output, dir, svg)
}

/// プレビュー: 標準入力から 1 行ずつ頼まれて描く。1 行ごとに ok か err を返す
///   geom <ファイル>            形を読み込む
///   draw <条件> <出力>         今の形を描く
/// 名前の区切りはタブ。標準入力が閉じたら終わる
pub fn serve() {
    use std::io::{BufRead, Write};
    let mut geo: Option<Geometry> = None;
    for l in std::io::stdin().lock().lines().map_while(Result::ok) {
        let a: Vec<&str> = l.split('\t').collect();
        let res = match a[..] {
            ["geom", p] => open(p).and_then(|mut r| Geometry::read(&mut r)).map(|g| geo = Some(g)),
            ["draw", c, o] => match geo.as_mut() {
                Some(g) => open(c).and_then(|mut r| draw(&mut r, Some(g), o, None, None)),
                None => Err("形がまだ届いていません".into()),
            },
            _ => Err("知らない頼みです".into()),
        };
        let mut out = std::io::stdout();
        let line = match res {
            Ok(()) => "ok".to_string(),
            Err(e) => format!("err\t{}", e.replace('\n', " ")),
        };
        if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
            return;
        }
    }
}

/// 見下ろす絵か。up は、カメラの座標（右・奥・上）で見た世界の上。見下ろすと、奥の向きの成分が負になる。
/// 透視では、地平線の高さ hz が絵の上へすっかり外れたとき。平行投影には地平線がないので、傾き（約 12 度から）で決める
fn looks_down(persp: bool, up: V3, hz: f32, hmm: f32) -> bool {
    if persp { up.z > 0.0 && hz < -0.05 * hmm } else { up.y < -0.2 }
}

fn draw(r: &mut Rd, geo: Option<&mut Geometry>, output: &str, dir: Option<&str>, svg: Option<&str>) -> Result<(), String> {
    if r.u()? != 0x3147_4e48 {
        return Err("hanga の場面のファイルではありません".into());
    }
    let (rw, rh) = (r.u()? as usize, r.u()? as usize);
    if rw == 0 || rh == 0 || rw > 32768 || rh > 32768 {
        return Err("絵の大きさが正しくありません".into());
    }
    let [paper, margin] = r.fs()?;
    // 1 枠線を彫る、2 下描き（細かく彫らない）、4 プレビューの仕上げ（F12 より控えめに細かく彫る）
    let flags = r.u()?;
    // 形の座標 → カメラの座標（右・奥・上）
    let mut vm: [f32; 12] = r.fs()?;
    let persp = r.u()? == 1;
    // 投影行列の要る所だけ: x = p0 X + p1 Z' + p2、y = p3 Y + p4 Z' + p5（透視なら奥行きで割る。Z' = −奥行き）
    let p: [f32; 6] = r.fs()?;
    let [near, up_x, up_y, up_z] = r.fs()?;
    let light = V3::unit(v3(r.f()?, r.f()?, r.f()?));
    let sky = r.u()?;
    // 落ちる影: 0 なし、1 絵の大半が影になるときはやめる、2 いつも
    let kage = r.u()?;
    let [grain, baren, kami, zure, mura, maisu, chigai, furubi] = r.fs()?;
    // 版木の減り。見当も甘くなるので、版ずれも増える
    let itami = crate::heri::itami(maisu);
    let zure = zure * (1.0 + 1.2 * itami);
    let touch = Touch { grain, baren, paper: kami, zure, mura, mai: maisu as u32, chigai };
    let [line, crease, power, hoso, iro, boka, sen] = r.fs()?;
    // すやり霞: 段の数（0 なら出さない）、太さ、最初の帯を立てる奥行き（0 なら自動）、形の番号
    let [dan, futosa, oku, tane] = r.fs()?;
    // 浮世絵の遠近の強さと、場面の東の向き
    let [enkin, ex, ey, ez] = r.fs()?;
    // 作風: 0 錦絵、1 白黒の木版。続けて、丸刀の幅、黒の量、影の中の明るさ、強弱、手前の荒さ、明暗の対比、光の筋、ワールドからカメラへの行列、光の並び
    let shiro = r.u()? == 1;
    let [haba, kuro, kage_no, kyojaku, arasa, taihi, suji] = r.fs()?;
    let world: [f32; 12] = r.fs()?;
    // 明暗の基準を固定するか、その値
    let kijun = (r.u()? == 1, r.fs()?);
    let kijun = kijun.0.then_some(kijun.1);
    let mut hikari = vec![];
    for _ in 0..r.u()? {
        let kind = r.u()?;
        let [px, py, pz, nx, ny, nz, e, rr, co, ci] = r.fs()?;
        hikari.push(crate::shiro::Hikari { kind, p: v3(px, py, pz), n: v3(nx, ny, nz), e, r: rr, cos: (co, ci) });
    }
    let mut inks = [sumi(); N];
    let mut force = [1.0; N];
    // SVG のレイヤーの名前
    let mut na = NAMES.map(String::from);
    for (p, (k, f)) in inks.iter_mut().zip(force.iter_mut()).enumerate() {
        let kind = r.u()?;
        let iro = crate::svg::ENOGU.get(kind as usize).unwrap_or(&"絵具");
        na[p] = if p == KEY { format!("主版（{iro}の線）") } else { format!("色版 {p}（{iro}）") };
        *k = pigment(kind, r.f()?).ok_or("知らない絵具の番号です")?;
        *f = r.f()?;
    }
    let order = [KEY, KI, USU, BENI, KOI];
    let mut mats = vec![];
    for _ in 0..r.u()? {
        let rgb = r.fs()?;
        let (auto, mask, line, shade, bokashi, sukeru, horisen) = (r.u()?, r.u()?, r.u()?, r.u()?, r.u()?, r.u()?, r.u()?);
        let hikaru = r.f()?;
        let shade = shade == 1 && !terasu(rgb, hikaru);
        mats.push(Material { rgb, plates: (auto == 0).then_some(mask & 15), line: line == 1, shade, bokashi, sukeru, horisen, hikaru, katana: r.u()?, shitsu: r.u()?, nami: None });
        let (on, [kan, futosa, tani, itadaki]) = (r.u()? == 1, r.fs()?);
        mats.last_mut().unwrap().nami = on.then_some(crate::nami::Set { kan, futosa, tani, itadaki });
    }
    let f12 = geo.is_none();
    let mut own = None;
    let geo = match geo {
        Some(g) => g,
        None => own.insert(Geometry::read(r)?),
    };
    if geo.parts.as_ref().is_none_or(|p| p.0 != crease) {
        geo.parts = Some((crease, parts(&geo.pos, &geo.tm, &geo.to, crease)));
    }
    // 浮世絵の遠近: 物の形を場面の中で変えてから、いつもどおりに見る
    let mut warped = None;
    if enkin > 0.0 && persp {
        let get = |a: &[u32], o: f32| -> Vec<V3> {
            let go = |p: V3| v3(vm[0] * p.x + vm[1] * p.y + vm[2] * p.z + vm[3] * o, vm[4] * p.x + vm[5] * p.y + vm[6] * p.z + vm[7] * o, vm[8] * p.x + vm[9] * p.y + vm[10] * p.z + vm[11] * o);
            (0..a.len() / 3).into_par_iter().map(|i| go(pt(a, i * 3))).collect()
        };
        let (mut a, mut b) = (get(&geo.pos, 1.0), get(&geo.nor, 0.0));
        let mut l: Vec<Vec<V3>> = geo.strokes.iter().map(|l| get(&l.iter().flat_map(|p| [p.x, p.y, p.z].map(f32::to_bits)).collect::<Vec<_>>(), 1.0)).collect();
        // 点の光は、いっしょに動く灯籠や行灯の中に残す
        let n = l.len();
        l.extend(hikari.iter().map(|h| if h.kind == 1 { vec![] } else { vec![h.p; 2] }));
        crate::enkin::warp(&mut a, &mut b, &geo.to, &mut l, v3(ex, ey, ez), v3(up_x, up_y, up_z), (p[0], p[3], p[4]), enkin);
        for (h, l) in hikari.iter_mut().zip(l.drain(n..)) {
            h.p = l.first().copied().unwrap_or(h.p);
        }
        let put = |a: Vec<V3>| -> Vec<u32> { a.par_iter().flat_map_iter(|p| [p.x, p.y, p.z].map(f32::to_bits)).collect() };
        warped = Some((put(a), put(b), l));
        vm = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    }
    let same = vm == [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let turn = |p: V3| if same { p } else { v3(vm[0] * p.x + vm[1] * p.y + vm[2] * p.z, vm[4] * p.x + vm[5] * p.y + vm[6] * p.z, vm[8] * p.x + vm[9] * p.y + vm[10] * p.z) };
    let move_ = |p: V3| if same { p } else { turn(p) + v3(vm[3], vm[7], vm[11]) };
    let (pos, nor, lines) = warped.as_ref().map_or((&geo.pos, &geo.nor, &geo.strokes), |w| (&w.0, &w.1, &w.2));
    let (tm, part) = (&geo.tm, &geo.parts.as_ref().unwrap().1);
    let nt = tm.len();
    if tm.par_iter().any(|&m| m as usize >= mats.len()) {
        return Err("素材の番号が正しくありません".into());
    }
    let mut strokes: Vec<Stroke> =
        lines.iter().map(|p| Stroke { p: p.iter().map(|&p| move_(p)).collect(), w: 0.30 * line, blue: false, water: false }).collect();

    // 線は 0.2 mm ほどなので、小さな絵では細かく彫ってから縮める
    let fine = 7.0 / (rw as f32 / paper);
    let sup = match flags & 6 {
        0 => fine.ceil(),
        4 => fine.round(),
        _ => 1.0,
    };
    let sup = (sup as usize).clamp(1, 4);
    let ppm = (rw * sup) as f32 / paper;
    let m = (margin.clamp(0.0, paper * 0.2).min(rh as f32 / rw as f32 * paper * 0.2) * ppm) as usize;
    let margin = (m as f32 + 0.01) / ppm;
    let (w, h) = (rw * sup - 2 * m, rh * sup - 2 * m);
    // カメラの枠の横幅を、絵の横幅に合わせる
    let s = w as f32 / rw as f32;
    let (hx, hy) = (rw as f32 / 2.0 * s, rh as f32 / 2.0 * s);
    let far = if persp { 0.0 } else { (0..nt * 3).into_par_iter().map(|i| move_(pt(pos, i * 3)).y).filter(|y| y.is_finite()).reduce(|| 1.0f32, f32::max) * 1.01 + 1.0 };
    let cam = Cam {
        cx: w as f32 / 2.0 + hx * if persp { -p[1] } else { p[2] },
        cy: h as f32 / 2.0 - hy * if persp { -p[4] } else { p[5] },
        fx: p[0] * hx,
        fy: p[3] * hy,
        eye: 0.0,
        persp,
        // 平行投影のビューポートは、視点の後ろも映す
        near: if persp { near.max(1e-4) } else { near },
        far,
    };
    // 地平線: 絵の中央を通る縦の線の上で、水平な向きが写る高さ
    let up = v3(up_x, up_y, up_z);
    let hmm = h as f32 / ppm;
    let hz = if persp && up.z.abs() > 1e-3 { (cam.cy + cam.fy * up.y / up.z) / ppm } else { hmm };
    let down = looks_down(persp, up, hz, hmm);
    let hz = if hz.is_finite() { hz.clamp(hmm * 0.3, hmm) } else { hmm };

    let mut v = View { w, h, ppm, horizon: hz, label: vec![0; w * h], inv: vec![0.0; w * h], cam };
    let mut mat = vec![u32::MAX; w * h];
    let mut obj = vec![u32::MAX; w * h];
    let mut lit = vec![0.0f32; w * h];
    // 写っている三角形
    let mut face = vec![u32::MAX; w * h];
    // 面がどれだけ上を向いているか
    let mut rise = vec![0.0f32; w * h];
    let push = &push_back(pos, tm, &geo.to, &mats);
    // 白黒では、面で作った雨も、太さのないカーブと同じ 1 本の線で彫る。面のままだと、灯りをさえぎって太い影を落とし、線は切れ切れになる
    let (ame, ito) = if shiro && mats.iter().any(|m| !m.line) { ame(pos, &geo.to, |t| !mats[tm[t] as usize].line && mats[tm[t] as usize].hikaru <= 0.0) } else { (vec![false; nt], vec![]) };
    strokes.extend(ito.iter().map(|&(a, b, d)| {
        let (a, b) = (move_(a), move_(b));
        let y = if persp { ((a.y + b.y) * 0.5).max(cam.near) } else { 1.0 };
        Stroke { p: vec![a, b], w: (d * cam.fx / y / ppm).clamp(0.30 * line, 1.2f32.max(0.30 * line)), blue: false, water: false }
    }));
    // 先に、写る三角形だけを画面の上に投影しておく
    struct Flat {
        t: u32,
        q: [(f32, f32, f32); 3],
        /// 角ごとの光の当たり方と、奥行きの逆数（平行投影では 1）
        n: [(f32, f32); 3],
        z: [f32; 3],
    }
    let flats: Vec<Flat> = (0..nt)
        .into_par_iter()
        .filter(|&t| !ame[t])
        .flat_map_iter(|t| {
            let q: [V3; 3] = std::array::from_fn(|k| move_(pt(pos, t * 9 + k * 3)));
            let n: [(f32, f32); 3] = std::array::from_fn(|k| {
                let n = turn(pt(nor, t * 9 + k * 3));
                (n.dot(light), n.dot(up))
            });
            // カメラの手前で切る。残りは 3 角形か 4 角形
            let (mut poly, mut c) = ([(V3::default(), (0.0f32, 0.0f32)); 4], 0);
            for k in 0..3 {
                let (a, b, na, nb) = (q[k], q[(k + 1) % 3], n[k], n[(k + 1) % 3]);
                if a.y >= cam.near {
                    poly[c] = (a, na);
                    c += 1;
                }
                if (a.y >= cam.near) != (b.y >= cam.near) {
                    let u = (cam.near - a.y) / (b.y - a.y);
                    let mut p = a + (b - a) * u;
                    p.y = cam.near;
                    poly[c] = (p, (lerp(na.0, nb.0, u), lerp(na.1, nb.1, u)));
                    c += 1;
                }
            }
            let v = &v;
            (1..c.saturating_sub(1)).filter_map(move |k| {
                let c = [poly[0], poly[k], poly[k + 1]];
                let mut q = c.map(|c| v.project(c.0));
                let b = push[t];
                if b > 0.0 {
                    // 透ける紙は、前後を比べるときだけ少し奥にあるとみなす
                    q = std::array::from_fn(|j| (q[j].0, q[j].1, if persp { 1.0 / (c[j].0.y + b) } else { q[j].2 - b }));
                }
                let out = |f: &dyn Fn(&(f32, f32, f32)) -> bool| q.iter().all(f);
                if out(&|q| q.0 < 0.0) || out(&|q| q.1 < 0.0) || out(&|q| q.0 > w as f32) || out(&|q| q.1 > h as f32) {
                    return None;
                }
                Some(Flat { t: t as u32, q, n: c.map(|c| c.1), z: c.map(|c| if persp { 1.0 / c.0.y } else { 1.0 }) })
            })
        })
        .collect();
    // 横の帯に分けて、並列に塗る
    let band = h.div_ceil(rayon::current_num_threads() * 2).max(1);
    v.label
        .par_chunks_mut(w * band)
        .zip(v.inv.par_chunks_mut(w * band))
        .zip(mat.par_chunks_mut(w * band).zip(lit.par_chunks_mut(w * band)))
        .zip(obj.par_chunks_mut(w * band).zip(rise.par_chunks_mut(w * band).zip(face.par_chunks_mut(w * band))))
        .enumerate()
        .for_each(|(b, (((label, inv), (mat, lit)), (obj, (rise, face))))| {
            for f in &flats {
                crate::view::fill(f.q, w, b * band, inv, |i, w| {
                    label[i] = part[f.t as usize];
                    mat[i] = tm[f.t as usize];
                    obj[i] = geo.to[f.t as usize];
                    face[i] = f.t;
                    // 透視では、重みに奥行きの逆数を掛ける
                    let z: [f32; 3] = std::array::from_fn(|j| w[j] * f.z[j]);
                    let mix = |g: &dyn Fn((f32, f32)) -> f32| (z[0] * g(f.n[0]) + z[1] * g(f.n[1]) + z[2] * g(f.n[2])) / (z[0] + z[1] + z[2]);
                    lit[i] = mix(&|n| n.0);
                    rise[i] = mix(&|n| n.1);
                });
            }
        });
    drop(flats);
    // 小さな面をまとめたら、素材もまとめた先に合わせる（ラベル 0 は空）
    let old = v.label.clone();
    v.merge_small(0.5);
    let mut owner: HashMap<u32, (u32, u32)> = HashMap::new();
    for i in 0..w * h {
        owner.entry(old[i]).or_insert((mat[i], obj[i]));
    }
    // ほかの物の前にあった、輪郭を彫らない小さな物（雪の粒など）の跡
    let mut ato = vec![false; w * h];
    for i in 0..w * h {
        if v.label[i] != old[i] {
            let o = owner[&v.label[i]];
            ato[i] = !shiro && mat[i] != u32::MAX && !mats[mat[i] as usize].line && obj[i] != o.1;
            (mat[i], obj[i]) = o;
        }
    }
    // 輪郭を彫れないほど細い物は、色を隣に譲って、墨の線にする
    let k = (hoso * ppm).round() as u32;
    let mut bar = vec![false; w * h];
    if k >= 2 {
        for o in obj.iter_mut().zip(&mat).filter(|(_, &m)| m != u32::MAX && !mats[m as usize].line).map(|x| x.0) {
            *o = u32::MAX;
        }
        bar = crate::hoso::thin(&obj, &v.inv, w, h, k, 3.0 * ppm);
        crate::hoso::give_way(&bar, &mut mat, w, h);
    }

    let table = combos(&inks, &order);
    // 素材ごとの広さと、となり合う長さ
    let mut area = vec![0.0f32; mats.len()];
    let mut border: HashMap<(u32, u32), f32> = HashMap::new();
    for i in 0..w * h {
        let a = mat[i];
        if a == u32::MAX {
            continue;
        }
        area[a as usize] += 1.0 / (ppm * ppm);
        for j in [(i % w + 1 < w).then_some(i + 1), (i + w < w * h).then_some(i + w)].into_iter().flatten() {
            let b = mat[j];
            if b != a && b != u32::MAX {
                *border.entry((a.min(b), a.max(b))).or_default() += 1.0 / ppm;
            }
        }
    }
    let iros: Vec<Iro> = mats.iter().zip(&area).map(|(m, &area)| Iro { rgb: m.rgb, area, fixed: m.plates }).collect();
    // 1 色の濃淡で摺るときは、陰だけが形を見せる頼りになる。いちばん近い版が明るい所と同じなら、次に近い、暗い版を使う
    let one = iro > 0.0 && hitoiro(&table.map(lab)) > 0.5;
    let kasane = |c: [f32; 3], a: u32| {
        let s = nearest(c, &table, a);
        let l = |s: u32| lab(table[s as usize])[0];
        if !one || l(s) < l(a) - 0.04 {
            return s;
        }
        // 離れすぎた暗さなら、付けない
        let dark = (0..16u32).filter(|&s| s & a == a && l(s) < l(a) - 0.04 && l(s) > c[0] - 0.2);
        dark.min_by(|&x, &y| (l(x) - c[0]).abs().total_cmp(&(l(y) - c[0]).abs())).unwrap_or(s)
    };
    let (goal, best): (Vec<[f32; 3]>, Vec<u32>) = assign(&iros, &border, &table, iro).into_iter().unzip();
    let mut set: Vec<[u32; 2]> = goal
        .iter()
        .zip(best)
        .zip(&mats)
        .map(|((&c, a), m)| {
            // 陰は、明るい所の版に別の版を重ねたもの。Oklab では、線形で 0.45 倍が 0.766 倍になる
            let base = if m.plates.is_some() { lab(table[a as usize]) } else { c };
            [a, if m.shade { kasane(base.map(|v| v * KAGE.cbrt()), a) } else { a }]
        })
        .collect();
    let bin: Vec<f32> = lit.iter().map(|&l| (l < 0.05) as u8 as f32).collect();
    let dark: Vec<bool> = blur(&bin, w, h, 0.35 * ppm).iter().map(|&b| b > 0.5).collect();
    let mut shade = vec![];
    if kage > 0 && !shiro {
        let tri = |t: usize| std::array::from_fn(|k| move_(pt(pos, t * 9 + k * 3)));
        shade = shadow(&v, &mats, &mat, &lit, light, kage == 1, nt, tri);
    }
    let mut span = vec![(f32::MAX, f32::MIN); mats.len()];
    let mut ds = vec![];
    for i in 0..w * h {
        if mat[i] != u32::MAX {
            let y = (i / w) as f32 / ppm;
            let s = &mut span[mat[i] as usize];
            *s = (s.0.min(y), s.1.max(y));
            if i % 97 == 0 {
                ds.push(v.dist(i));
            }
        }
    }
    ds.sort_by(f32::total_cmp);
    // 透視では手前寄りの物の距離、平行投影では写っている幅
    let near = if persp { ds.get(ds.len() / 5).copied().unwrap_or(1.0) } else { w as f32 / cam.fx };
    // 小さな物の跡の奥行きが元のままだと、まとめた先の物の輪郭がそこに彫られて、黒い点になる
    umeru(&ato, &v.label, w, &mut v.inv);

    // 自動のぼかし: 上を向いた広い面は地面、遠くの広い物は山とみなす。紙の白で残した地面は、青くなるのでぼかさない
    let heikin = heikin(&v, &mat, &face, &rise, mats.len());
    let all = hmm * w as f32 / ppm;
    let mut auto: Vec<Boka> = (0..mats.len())
        .map(|m| {
            let (rise, dist) = heikin[m];
            if mats[m].bokashi != 3 || boka <= 0.0 || area[m] < 0.015 * all {
                Boka::Off
            } else if persp && dist > near * 4.0 && (rise < 0.8 || rise < 0.97 && span[m].0 < hz - 0.03 * hmm) {
                Boka::Far
            } else if rise > 0.6 && span[m].1 > hmm * 0.75 && set[m][0] != 0 {
                Boka::Ground
            } else {
                Boka::Off
            }
        })
        .collect();
    // 広い面の薄い色は、絵具を薄くして摺る
    let mut usui: Vec<Option<[f32; N]>> = vec![None; mats.len()];
    for m in 0..mats.len() {
        if shiro || iro <= 0.0 || mats[m].plates.is_some() || mats[m].nami.is_some() || auto[m] == Boka::Ground {
            continue;
        }
        if let Some(x) = usuku(set[m][0], goal[m], lab(mats[m].rgb)[0], area[m] / all, &inks, &order) {
            // 陰は、今までどおりの版で摺る
            let s = (1..N).filter(|&p| x[p] > 0.0).map(|p| 1 << (p - 1)).sum();
            set[m] = [s, if mats[m].shade { set[m][1] } else { s }];
            usui[m] = Some(x);
        }
    }
    let ground = (0..mats.len()).filter(|&m| auto[m] == Boka::Ground).map(|m| span[m].0).fold(hmm, f32::min);

    let mut kasumi = (u32::MAX - 1, vec![]);
    if dan >= 1.0 {
        // 物ごとの距離と、絵の中の下端
        let mut of: HashMap<u32, Vec<(f32, f32)>> = HashMap::new();
        for y in (0..h).step_by(3) {
            for i in (y * w..y * w + w).step_by(3) {
                if mat[i] != u32::MAX && face[i] != u32::MAX {
                    of.entry(geo.to[face[i] as usize]).or_default().push((v.dist(i), y as f32 / ppm));
                }
            }
        }
        let close = of.values().flatten().map(|p| p.0).fold(f32::MAX, f32::min);
        // 平行投影では、奥行きに比べる元がないので、写っている幅を足して比べる
        let key = |d: f32| if persp { d.max(1e-6).ln() } else { (d - close + near).max(1e-6).ln() };
        let mut whole: HashMap<u32, f32> = HashMap::new();
        let mut mono = vec![];
        for (o, mut p) in of {
            p.sort_by(|a, b| a.0.total_cmp(&b.0));
            let at = |t: f32| key(p[((p.len() - 1) as f32 * t) as usize].0);
            // 手前から奥まで続く地面は、画素ごとに前後を決める。ほかの物は途中で切らない。
            // 裾の広い山も奥行きは長いが、手前の端がもう遠いので、ひとまとまりとみなす
            let long = at(0.95) - at(0.05) > 0.6;
            if long && !(persp && at(0.05) > key(near) + 0.9) {
                continue;
            }
            let far = at(if long { 0.05 } else { 0.5 });
            whole.insert(o, far);
            let area = p.len() as f32 * 9.0 / (w * h) as f32;
            if area > 0.0015 {
                p.sort_by(|a, b| a.1.total_cmp(&b.1));
                mono.push(crate::kasumi::Mono { far, foot: p[(p.len() - 1) * 19 / 20].1, area });
            }
        }
        let tall = hmm * 0.13 * futosa;
        let oku = (oku > 0.0).then(|| key(oku));
        let obi = crate::kasumi::place(&mut mono, dan as usize, oku, down, tall, hz, hmm, tane as i32 % 2 != 0);
        let far: Vec<f32> = (0..w * h)
            .into_par_iter()
            .map(|i| if face[i] == u32::MAX || mat[i] == u32::MAX { f32::MAX } else { whole.get(&geo.to[face[i] as usize]).copied().unwrap_or_else(|| key(v.dist(i))) })
            .collect();
        // 霞は、紙の地を残すだけの、線のない面
        let no = mats.len() as u32;
        mats.push(Material { rgb: [1.0; 3], plates: Some(0), line: false, shade: false, bokashi: 0, sukeru: 0, horisen: 0, hikaru: 0.0, katana: 0, shitsu: 0, nami: None });
        set.push([0, 0]);
        usui.push(None);
        span.push((0.0, hmm));
        auto.push(Boka::Off);
        kasumi = (no, vec![false; w * h]);
        for (k, o) in obi.iter().enumerate() {
            let s = crate::kasumi::shape(o, tane as i32 * 7 + k as i32, w, h, ppm, tall);
            // すべての物の前に出す帯は、inv がいちばん近い物の 2 倍になる所へ。平行投影の距離は負にもなるので、半分にはしない
            let front = if persp { close * 0.5 } else { close - (v.cam.far - close) };
            let d = if o.far == f32::MIN { front } else if persp { o.far.exp() } else { o.far.exp() - near + close };
            let inv = if persp { 1.0 / d } else { v.cam.far - d };
            for i in 0..w * h {
                if s[i] && far[i] <= o.far {
                    kasumi.1[i] = true;
                } else if s[i] {
                    (mat[i], v.label[i], v.inv[i], bar[i], face[i]) = (no, u32::MAX, v.inv[i].max(inv), false, u32::MAX);
                }
            }
        }
    }

    // 波を彫る水面。高さは場面の座標で測る（world は、場面からカメラへの変換）
    let sekai = |p: V3, o: f32| {
        let (a, q) = (&world, v3(p.x - world[3] * o, p.y - world[7] * o, p.z - world[11] * o));
        v3(a[0] * q.x + a[4] * q.y + a[8] * q.z, a[1] * q.x + a[5] * q.y + a[9] * q.z, a[2] * q.x + a[6] * q.y + a[10] * q.z)
    };
    let nami: Vec<Option<crate::nami::Nami>> = (0..mats.len())
        .map(|m| {
            let set = mats[m].nami?;
            // 高さの基準は、写っている所でなく水面の全体から決める。視点を動かしても、線が水の上に留まる
            let of: Vec<usize> = (0..nt).filter(|&t| tm[t] as usize == m).collect();
            let z = of.iter().step_by(of.len() / 200_000 + 1).map(|&t| sekai(move_(pt(pos, t * 9)), 1.0).z).collect();
            let d: Vec<f32> = (0..w * h).step_by(53).filter(|&i| mat[i] as usize == m && face[i] != u32::MAX).map(|i| v.dist(i)).collect();
            let haba = if persp { near } else { w as f32 / cam.fx };
            crate::nami::Nami::new(set, z, d, haba, persp.then(|| sekai(V3::default(), 1.0)), sekai(v3(0.0, 1.0, 0.0), 0.0))
        })
        .collect();

    if shiro {
        use crate::shiro::*;
        let new = || Ki::new((0..nt).into_par_iter().filter(|&t| !ame[t]).map(|t| (std::array::from_fn(|k| pt(pos, t * 9 + k * 3)), tm[t])).collect());
        if geo.ki.as_ref().is_some_and(|k| k.0 != ame) {
            geo.ki = None;
        }
        let ki = if warped.is_some() { &new() } else { &geo.ki.get_or_insert_with(|| (ame.clone(), new())).1 };
        // カメラの座標から、形の座標へ戻す。vm は向きと位置だけを変える
        let inn = |p: V3, o: f32| {
            let q = v3(p.x - vm[3] * o, p.y - vm[7] * o, p.z - vm[11] * o);
            if same { p } else { v3(vm[0] * q.x + vm[4] * q.y + vm[8] * q.z, vm[1] * q.x + vm[5] * q.y + vm[9] * q.z, vm[2] * q.x + vm[6] * q.y + vm[10] * q.z) }
        };
        let of = |t: usize| -> [V3; 3] { std::array::from_fn(|k| move_(pt(pos, t * 9 + k * 3))) };
        // 細かい面の集まり（木の葉など）は、物ごと、素材ごとにまとめて彫る
        const OBJ: u32 = 1 << 30;
        let mut wide: HashMap<u32, u32> = HashMap::new();
        for i in (0..w * h).filter(|&i| face[i] != u32::MAX) {
            *wide.entry(v.label[i]).or_default() += 1;
            *wide.entry(geo.to[face[i] as usize] | OBJ).or_default() += 1;
        }
        let min = (10.0 * ppm * ppm) as u32;
        let key: Vec<u32> = (0..w * h)
            .into_par_iter()
            .map(|i| {
                if face[i] == u32::MAX || mat[i] == u32::MAX {
                    return if mat[i] == kasumi.0 { KASUMI } else { SORA };
                }
                let o = geo.to[face[i] as usize] | OBJ;
                if wide[&v.label[i]] >= min { v.label[i] } else if wide[&o] >= min { o } else { mat[i] | OBJ << 1 }
            })
            .collect();
        // 物の軸。同じ物の三角形は続けて並んでいる
        let mut axis: HashMap<u32, (V3, bool)> = HashMap::new();
        let mut a = 0;
        while a < nt {
            let b = a + geo.to[a..].iter().take_while(|&&t| t == geo.to[a]).count();
            if wide.contains_key(&(geo.to[a] | OBJ)) {
                let p: Vec<V3> = (a..b).step_by(((b - a) / 20000).max(1)).flat_map(of).collect();
                let x = crate::horisen::axis(p.iter().copied(), up);
                // まっすぐ立つ柱も、軸は上になる。細長い物かどうかを、広がりで確かめる
                let (lo, hi) = p.iter().map(|q| q.dot(x)).fold((f32::MAX, f32::MIN), |s, d| (s.0.min(d), s.1.max(d)));
                let c = p.iter().fold(V3::default(), |s, &q| s + q) * (1.0 / p.len() as f32);
                let r = p.iter().map(|&q| (q - c - x * (q - c).dot(x)).len()).fold(0.0, f32::max);
                axis.insert(geo.to[a], (x, hi - lo > 4.0 * r));
            }
            a = b;
        }
        let men = |i: usize| -> Option<Men> {
            if face[i] == u32::MAX {
                return None;
            }
            let t = face[i] as usize;
            let (p, q) = (crate::kage::point(&v, i), of(t));
            let n: [V3; 3] = std::array::from_fn(|k| turn(pt(nor, t * 9 + k * 3)));
            // 三角形の中の位置から、なめらかな面の向きを求める
            let (e, f, g) = (q[1] - q[0], q[2] - q[0], p - q[0]);
            let (ee, ef, ff, ge, gf) = (e.dot(e), e.dot(f), f.dot(f), g.dot(e), g.dot(f));
            let det = ee * ff - ef * ef;
            let (b, c) = if det > 0.0 { (((ff * ge - ef * gf) / det).clamp(0.0, 1.0), ((ee * gf - ef * ge) / det).clamp(0.0, 1.0)) } else { (0.0, 0.0) };
            let flat = e.cross(f).unit();
            let s = (n[0] * (1.0 - b - c) + n[1] * b + n[2] * c).unit();
            let m = tm[t];
            let a = axis.get(&geo.to[t]).and_then(|&(a, long)| match mats[m as usize].horisen {
                1 => Some(a),
                2 => Some(flat.cross(a)),
                _ => long.then_some(a),
            });
            let n = if s.dot(flat) < 0.0 { -s } else { s };
            let (mut a, mut yama) = (a, None);
            if let Some(k) = &nami[m as usize] {
                let q = sekai(p, 1.0);
                let d = k.muki(q, sekai(n, 0.0));
                let d = v3(world[0] * d.x + world[1] * d.y + world[2] * d.z, world[4] * d.x + world[5] * d.y + world[6] * d.z, world[8] * d.x + world[9] * d.y + world[10] * d.z).unit();
                // 凪いだ水面では、刀を横に寝かせる。むらの線をそのままたどると、木の節のような渦になる
                let d = if d.x < 0.0 { -d } else { d } * (1.0 - 0.85 * k.nagi) + v3(0.85 * k.nagi, 0.0, 0.0);
                a = (d.len() > 1e-3).then(|| d.unit());
                yama = Some(k.takasa(q));
            }
            Some(Men { p, n, g: flat, a, mat: m, yama })
        };
        if hikari.is_empty() {
            hikari.push(Hikari { kind: 1, p: light, n: -light, e: 1.0, r: 0.01, cos: (0.0, 0.0) });
        }
        let zai: Vec<Zai> = mats.iter().map(|m| Zai { rgb: m.rgb, thin: m.sukeru != 0, line: m.line, hikaru: m.hikaru, katana: m.katana, shitsu: m.shitsu }).collect();
        let set = Set { haba, kuro, kyojaku, taihi, suji, view: world, enkin: arasa, kage: kage_no, sky, draft: flags & 2 != 0, frame: flags & 1 != 0, up, kijun };
        let (mut cut, kijun) = hori(&v, men, &key, |k| k >= OBJ && k < KASUMI, ki, inn, &zai, &hikari, &bar, &strokes, &set);
        for (m, k) in nami.iter().enumerate().filter_map(|(m, k)| Some((m, k.as_ref()?))) {
            let mizu = |i: usize| (mat[i] as usize == m && face[i] != u32::MAX).then(|| sekai(crate::kage::point(&v, i), 1.0));
            let ban = k.horu(&v, mizu, false);
            for i in 0..w * h {
                cut[i] = cut[i].min(1.0 - ban.shiroi[i]).max(ban.sen[i]);
            }
        }
        let mut block = [Block { ink: vec![1.0; w * h], cut }];
        if f12 {
            println!("kijun {}", kijun.map(|k| k.to_string()).join(" "));
        }
        crate::heri::herasu(&mut block[0], KEY, w, h, ppm, itami);
        crate::furubi::furubi(&mut block[0], KEY, w, h, ppm, furubi);
        if let Some(d) = dir {
            std::fs::create_dir_all(d).map_err(|e| format!("{d}: {e}"))?;
            crate::save_blocks(d, &v, &block)?;
        }
        if let Some(path) = svg {
            let t = Touch { zure: 0.0, ..touch };
            let mut s = Sheet::new(&v, t, margin);
            let mae = s.rgb8();
            s.print(&v, &block[0], KEY, &inks[KEY], force[KEY], t);
            let ato = s.rgb8();
            let [mae, ato] = [&mae, &ato].map(|rgb| Kami { rgb, w: s.w, m });
            let mut o = Svg::new(&v, margin, &mae);
            o.shiro(&block[0].cut, &mae, &ato);
            o.save(path)?;
        }
        let mut sheet = Sheet::new(&v, touch, margin);
        sheet.print(&v, &block[0], KEY, &inks[KEY], force[KEY], touch);
        if let Some(d) = dir {
            crate::save(&format!("{d}/suri_1.png"), sheet.w, sheet.h, &sheet.rgb8(), ppm)?;
        }
        return put(&sheet, output, rw, rh, sup);
    }

    let mut plan = BlenderPlan { v: &v, mat, dark, shadow: shade, bar: &bar, mats: &mats, set, usui, span, auto, boka, ground, sky, line, power, near, kasumi, mizugiwa: HashSet::new() };
    plan.mizugiwa = plan.nagaku_sessuru();
    let mut blocks = carve(&plan, &strokes, &v, flags & 1 != 0, power);
    for (m, k) in nami.iter().enumerate().filter_map(|(m, k)| Some((m, k.as_ref()?))) {
        let mizu = |i: usize| (plan.mat[i] as usize == m && face[i] != u32::MAX).then(|| sekai(crate::kage::point(&v, i), 1.0));
        let ban = k.horu(&v, mizu, true);
        // もともと濃い藍で摺る水では、線が見えなくなるので主版に彫る
        let fukai = plan.set[m][0] >> (KOI - 1) & 1 == 1;
        for i in 0..w * h {
            if ban.tani[i] > 0.0 && !fukai {
                let b = &mut blocks[KOI];
                b.ink[i] = lerp(0.5, b.ink[i].max(0.5), b.cut[i]);
                b.cut[i] = b.cut[i].max(ban.tani[i]);
            }
            for b in &mut blocks[1..] {
                b.cut[i] = b.cut[i].min(1.0 - ban.shiroi[i]);
            }
            if ban.sen[i] > 0.0 {
                let b = &mut blocks[if fukai { KEY } else { KOI }];
                b.ink[i] = b.ink[i].max(ban.sen[i]);
                b.cut[i] = b.cut[i].max(ban.sen[i]);
            }
        }
    }
    if sen > 0.0 {
        let of = |t: usize| -> [V3; 3] { std::array::from_fn(|k| move_(pt(pos, t * 9 + k * 3))) };
        let norm = |t: usize| -> [V3; 3] { std::array::from_fn(|k| turn(pt(nor, t * 9 + k * 3))) };
        let flow = flow(&plan, &face, &obj, tm, &geo.to, of, norm, light, up);
        if !flow.is_empty() {
            for (p, wd) in crate::horisen::lines(&flow, w, h, ppm, 2.3 / sen, 0.24 * line) {
                engrave(&mut blocks[KEY].cut, w, h, &p, &wd);
            }
        }
    }
    if bar.iter().any(|&b| b) {
        let m: Vec<f32> = bar.iter().map(|&b| b as u8 as f32).collect();
        // 角を刃の分だけ丸める
        let m = blur(&m, w, h, (0.10 * ppm).max(0.5));
        blocks[KEY].cut.par_iter_mut().zip(&m).for_each(|(c, &m)| *c = c.max(smooth(0.30, 0.60, m)));
    }
    for (p, b) in blocks.iter_mut().enumerate() {
        crate::heri::herasu(b, p, w, h, ppm, itami);
        crate::furubi::furubi(b, p, w, h, ppm, furubi);
    }
    if let Some(d) = dir {
        std::fs::create_dir_all(d).map_err(|e| format!("{d}: {e}"))?;
        crate::save_blocks(d, &v, &blocks)?;
    }
    if let Some(path) = svg {
        // 図形の色を測るために、版ずれのない紙へ 1 版ずつ摺る
        let t = Touch { zure: 0.0, ..touch };
        let mut s = Sheet::new(&v, t, margin);
        s.hajiki = 0.9 * power.min(1.0);
        let mut mae = s.rgb8();
        let mut o = Svg::new(&v, margin, &Kami { rgb: &mae, w: s.w, m });
        for &p in &order {
            s.print(&v, &blocks[p], p, &inks[p], force[p], t);
            let ato = s.rgb8();
            let [a, b] = [&mae, &ato].map(|rgb| Kami { rgb, w: s.w, m });
            if p == KEY {
                o.omohan(&na[p], &blocks[p].cut, &b);
            } else {
                o.irohan(p, &na[p], &blocks[p], &blocks[KEY].cut, &a, &b);
            }
            mae = ato;
        }
        o.save(path)?;
    }
    let mut sheet = Sheet::new(&v, touch, margin);
    sheet.hajiki = 0.9 * power.min(1.0);
    for (n, &p) in order.iter().enumerate() {
        sheet.print(&v, &blocks[p], p, &inks[p], force[p], touch);
        if let Some(d) = dir {
            crate::save(&format!("{d}/suri_{}.png", n + 1), sheet.w, sheet.h, &sheet.rgb8(), ppm)?;
        }
    }
    put(&sheet, output, rw, rh, sup)
}

/// 摺り上がりを、もとの大きさに縮めて書く
fn put(sheet: &Sheet, output: &str, rw: usize, rh: usize, sup: usize) -> Result<(), String> {
    let lin = sheet.linear();
    // Blender の並び（下の行から、RGBA）で書く
    let k = 1.0 / (sup * sup) as f32;
    let px: Vec<u8> = (0..rw * rh)
        .into_par_iter()
        .flat_map_iter(|i| {
            let (x, y) = (i % rw, rh - 1 - i / rw);
            let mut c = [0.0f32; 4];
            for j in 0..sup * sup {
                let q = lin[(y * sup + j / sup) * sheet.w + x * sup + j % sup];
                for a in 0..3 {
                    c[a] += q[a].max(0.0) * k;
                }
            }
            c[3] = 1.0;
            c.into_iter().flat_map(f32::to_le_bytes)
        })
        .collect();
    std::fs::write(output, px).map_err(|e| format!("{output}: {e}"))
}

/// 彫り線の流れ。彫る物がなければ空
#[allow(clippy::too_many_arguments)]
fn flow(
    plan: &BlenderPlan,
    face: &[u32],
    obj: &[u32],
    tm: &[u32],
    to: &[u32],
    tri: impl Fn(usize) -> [V3; 3] + Sync,
    nor: impl Fn(usize) -> [V3; 3] + Sync,
    light: V3,
    up: V3,
) -> Vec<Option<crate::horisen::Nagare>> {
    let (v, w, h) = (plan.v, plan.v.w, plan.v.h);
    let kind: Vec<u32> = (0..plan.mats.len())
        .map(|m| match plan.mats[m].horisen {
            3 if plan.auto[m] == Boka::Far => 1,
            3 => 0,
            k => k,
        })
        .collect();
    if kind.iter().all(|&k| k == 0) {
        return vec![];
    }
    // 自動では、木の葉のような細かい面の集まりには彫らない
    let mut wide: HashMap<u32, u32> = HashMap::new();
    let mut seen: HashMap<u32, V3> = HashMap::new();
    for i in 0..w * h {
        if plan.mat[i] != u32::MAX && kind[plan.mat[i] as usize] != 0 {
            *wide.entry(v.label[i]).or_default() += 1;
            seen.entry(obj[i]).or_default();
        }
    }
    // 物の軸。同じ物の三角形は続けて並んでいる
    let mut a = 0;
    while a < to.len() {
        let b = a + to[a..].iter().take_while(|&&t| t == to[a]).count();
        if let Some(x) = seen.get_mut(&to[a]) {
            // 大きな物は、とびとびに見る
            let skip = ((b - a) / 20000).max(1);
            let p: Vec<V3> = (a..b).step_by(skip).flat_map(&tri).collect();
            *x = crate::horisen::axis(p.iter().copied(), up);
        }
        a = b;
    }
    let min = (60.0 * v.ppm * v.ppm) as u32;
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let m = plan.mat[i];
            if m == u32::MAX || kind[m as usize] == 0 || plan.bar[i] || face[i] == u32::MAX {
                return None;
            }
            let t = face[i] as usize;
            // 小さな面をまとめた所は、写っている三角形と素材が合わない
            if tm[t] != m || to[t] != obj[i] || plan.mats[m as usize].horisen == 3 && wide[&v.label[i]] < min {
                return None;
            }
            let (p, q, n) = (crate::kage::point(v, i), tri(t), nor(t));
            // 三角形の中の位置から、なめらかな面の向きを求める
            let (e, f, g) = (q[1] - q[0], q[2] - q[0], p - q[0]);
            let (ee, ef, ff, ge, gf) = (e.dot(e), e.dot(f), f.dot(f), g.dot(e), g.dot(f));
            let det = ee * ff - ef * ef;
            if !(det.abs() > 0.0) {
                return None;
            }
            let (b, c) = (((ff * ge - ef * gf) / det).clamp(0.0, 1.0), ((ee * gf - ef * ge) / det).clamp(0.0, 1.0));
            let n = (n[0] * (1.0 - b - c) + n[1] * b + n[2] * c).unit();
            let a = *seen.get(&obj[i])?;
            // 向きは面そのものから。なめらか表示の法線は、端の丸みに引かれて線が広がる
            let flat = e.cross(f).unit();
            let along = a - flat * flat.dot(a);
            // 軸の先を向いた面では、向きが決まらない
            if along.len() < 0.12 {
                return None;
            }
            let d = if kind[m as usize] == 2 { flat.cross(a) } else { along }.unit();
            // 紙の上の向き
            let cam = &v.cam;
            let s = if cam.persp {
                (cam.fx * (d.x * p.y - p.x * d.y), -cam.fy * (d.z * p.y - (p.z - cam.eye) * d.y))
            } else {
                (cam.fx * d.x, -cam.fy * d.z)
            };
            let l = s.0.hypot(s.1);
            if !(l > 0.0) {
                return None;
            }
            let eye = if cam.persp { v3(p.x, p.y, p.z - cam.eye).unit() } else { v3(0.0, 1.0, 0.0) };
            let shade = plan.dark[i] || plan.shadow.get(i).is_some_and(|&s| s);
            let y = (i / w) as f32 / v.ppm;
            let haze = if plan.auto[m as usize] == Boka::Far { 1.0 - 0.9 * plan.boka * plan.haze(m, y) } else { 1.0 };
            Some(crate::horisen::Nagare {
                d: (s.0 / l, s.1 / l),
                part: v.label[i],
                light: if shade { 0.0 } else { n.dot(light).clamp(0.0, 1.0) },
                face: n.dot(eye).abs(),
                w: haze,
            })
        })
        .collect()
}

/// 陰の明るさ。明るい所の何倍か
const KAGE: f32 = 0.45;

/// 日や灯りのように、自分の光だけで陰の色より明るい素材か。光が当たらなくても暗くならないので、陰も影も重ねない
fn terasu(rgb: [f32; 3], hikaru: f32) -> bool {
    let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    hikaru > 0.0 && hikaru / std::f32::consts::PI >= KAGE * y
}

/// 落ちる影と陰を合わせた形。影を彫らないときは空
#[allow(clippy::too_many_arguments)]
fn shadow(v: &View, mats: &[Material], mat: &[u32], lit: &[f32], light: V3, auto: bool, nt: usize, tri: impl Fn(usize) -> [V3; 3] + Sync) -> Vec<bool> {
    let (w, h, ppm) = (v.w, v.h, v.ppm);
    // 影の縁は丸めて彫るので、0.3 mm おきに調べれば足りる
    let step = ((0.3 * ppm) as usize).max(1);
    let (gw, gh) = (w.div_ceil(step), h.div_ceil(step));
    let at = |g: usize| (g / gw * step + step / 2).min(h - 1) * w + (g % gw * step + step / 2).min(w - 1);
    let want: Vec<u32> = (0..gw * gh).filter(|&g| mat[at(g)] != u32::MAX && lit[at(g)] >= 0.05).map(|g| g as u32).collect();
    let pts: Vec<crate::kage::Point> = want
        .par_iter()
        .map(|&g| {
            let i = at(g as usize);
            let dist = v.dist(i);
            let px = if v.cam.persp { dist / v.cam.fx } else { 1.0 / v.cam.fx };
            // 透ける紙は少し奥にあるとみなして塗ったので、その分も見込む
            let thin = if mats[mat[i] as usize].sukeru != 0 { 0.05 } else { 0.0 };
            crate::kage::Point { p: crate::kage::point(v, i), gap: px * 3.0 / lit[i].max(0.15) + dist * 1e-4 + thin, dist }
        })
        .collect();
    let hit = crate::kage::cast(&pts, light, nt, tri);
    let n = hit.iter().filter(|&&h| h).count();
    // 屋内など、光がほとんど届かない絵では、影だけで真っ暗になるのでやめる
    if n == 0 || auto && n * 10 > gw * gh * 6 {
        return vec![];
    }
    let mut on: Vec<bool> = (0..gw * gh).map(|g| mat[at(g)] != u32::MAX && lit[at(g)] < 0.05).collect();
    for (&g, &h) in want.iter().zip(&hit) {
        on[g as usize] |= h;
    }
    // 木もれ日のような細かい点は、彫れる大きさにまとめる
    let mm = ppm / step as f32;
    let soft = blur(&on.iter().map(|&b| b as u8 as f32).collect::<Vec<_>>(), gw, gh, 0.5 * mm);
    let mut on: Vec<bool> = soft.iter().map(|&b| b > 0.5).collect();
    crate::kage::clean(&mut on, gw, gh, (8.0 * mm * mm) as usize);
    // もとの細かさに戻すときに、升目の角を丸める
    let big: Vec<f32> = (0..w * h).into_par_iter().map(|i| on[(i / w / step) * gw + i % w / step] as u8 as f32).collect();
    let big = blur(&big, w, h, 0.35 * ppm);
    big.par_iter().map(|&b| b > 0.5).collect()
}

/// 透ける素材の三角形を、前後を比べるときにどれだけ奥へ下げるか（場面の長さ）
fn push_back(pos: &[u32], tm: &[u32], to: &[u32], mats: &[Material]) -> Vec<f32> {
    /// この深さまでの裏の物が透ける。障子の桟の奥行きは 2〜3 cm
    const DEPTH: f32 = 0.03;
    /// 紙とみなす広さ（平方 m）。木の葉も光を通すが、裏の枝は透かさない
    const WIDE: f32 = 0.02;
    let mut out = vec![0.0; tm.len()];
    let mut a = 0;
    while a < to.len() {
        let b = (a..to.len()).find(|&t| to[t] != to[a]).unwrap_or(to.len());
        let kind = |t: usize| mats[tm[t] as usize].sukeru;
        if (a..b).any(|t| kind(t) != 0) {
            let n = |t: usize| {
                let p: [V3; 3] = std::array::from_fn(|k| pt(pos, t * 9 + k * 3));
                (p[1] - p[0]).cross(p[2] - p[0]) * 0.5
            };
            let big = (a..b).map(n).max_by(|x, y| x.dot(*x).total_cmp(&y.dot(*y))).unwrap().unit();
            let area: f32 = (a..b).map(|t| n(t).dot(n(t)).sqrt()).sum();
            let flat = area >= WIDE && (a..b).all(|t| n(t).cross(big).dot(n(t).cross(big)).sqrt() <= 0.02 * area);
            for t in a..b {
                if kind(t) == 1 || (kind(t) == 2 && flat) {
                    out[t] = DEPTH;
                }
            }
        }
        a = b;
    }
    out
}

/// 三角形を、角ばった折れ目で区切った面に分ける。面の番号は 1 から。同じ物の三角形は続けて並んでいる
fn parts(pos: &[u32], tm: &[u32], to: &[u32], crease: f32) -> Vec<u32> {
    let mut at = vec![0];
    at.extend((1..to.len()).filter(|&t| to[t] != to[t - 1]));
    at.push(to.len());
    at.par_windows(2)
        .flat_map_iter(|w| {
            let (a, b) = (w[0], w[1]);
            object_parts(&pos[a * 9..b * 9], &tm[a..b], crease).into_iter().map(move |p| p + a as u32)
        })
        .collect()
}

fn object_parts(pos: &[u32], tm: &[u32], crease: f32) -> Vec<u32> {
    let n = tm.len();
    let v = |t: usize, k: usize| -> [u32; 3] { std::array::from_fn(|a| if pos[t * 9 + k * 3 + a] == 0x8000_0000 { 0 } else { pos[t * 9 + k * 3 + a] }) };
    let nrm: Vec<V3> = (0..n)
        .map(|t| {
            let p = |k| {
                let c = v(t, k).map(f32::from_bits);
                v3(c[0], c[1], c[2])
            };
            (p(1) - p(0)).cross(p(2) - p(0)).unit()
        })
        .collect();
    let mut up: Vec<u32> = (0..n as u32).collect();
    fn root(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    let limit = crease.cos();
    let mut edges: HashMap<([u32; 3], [u32; 3]), u32> = HashMap::with_capacity(n * 3 / 2);
    for t in 0..n {
        for k in 0..3 {
            let (a, b) = (v(t, k), v(t, (k + 1) % 3));
            let key = if a < b { (a, b) } else { (b, a) };
            match edges.get(&key) {
                Some(&o) => {
                    // つぶれた三角形は向きが決まらないので、いつも隣とつなぐ
                    let flat = nrm[t].len() < 0.5 || nrm[o as usize].len() < 0.5;
                    if tm[t] == tm[o as usize] && (flat || nrm[t].dot(nrm[o as usize]) > limit) {
                        let (x, y) = (root(&mut up, t as u32), root(&mut up, o));
                        up[x as usize] = y;
                    }
                }
                None => {
                    edges.insert(key, t as u32);
                }
            }
        }
    }
    (0..n as u32).map(|t| root(&mut up, t) + 1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 雨は細長い小片の集まりだけ() {
        // 長さ l、幅 d のひし形を n 枚
        let hisi = |n: usize, l: f32, d: f32| -> (Vec<u32>, Vec<u32>) {
            let pos = (0..n).flat_map(|i| {
                let x = i as f32;
                let (a, b, c, e) = ([x, 0.0, 0.0], [x + d / 2.0, 0.0, l / 2.0], [x, 0.0, l], [x - d / 2.0, 0.0, l / 2.0]);
                [a, b, c, a, c, e].into_iter().flatten().map(f32::to_bits)
            });
            (pos.collect(), vec![0; n * 2])
        };
        let (pos, to) = hisi(20, 1.0, 0.005);
        let (mask, ito) = ame(&pos, &to, |_| true);
        assert!(mask.iter().all(|&m| m) && ito.len() == 20);
        assert!(ito.iter().all(|i| ((i.0 - i.1).len() - 1.0).abs() < 1e-4 && (i.2 - 0.005).abs() < 1e-4));
        // 長さのばらつく雨は、短めの粒もまとめて雨とみなす。太い小片の混ざる物では、細長い粒だけ
        let maze = |d: f32| {
            let mut pos = hisi(10, 1.0, 0.02).0;
            // 角が重なると 1 つの小片にまとまるので、横へずらす
            pos.extend(hisi(20, 1.0, d).0.chunks(3).flat_map(|p| [(f32::from_bits(p[0]) + 100.0).to_bits(), p[1], p[2]]));
            ame(&pos, &[0; 60], |_| true).1.len()
        };
        assert!(maze(0.04) == 30 && maze(0.3) == 10);
        // 木の葉のような太い小片、数本だけの竿、輪郭を彫る素材は、雨ではない
        let (pos, to) = hisi(20, 1.0, 0.3);
        assert!(ame(&pos, &to, |_| true).1.is_empty());
        let (pos, to) = hisi(3, 1.0, 0.005);
        assert!(ame(&pos, &to, |_| true).1.is_empty());
        let (pos, to) = hisi(20, 1.0, 0.005);
        assert!(ame(&pos, &to, |_| false).1.is_empty());
    }

    #[test]
    fn すき間の空は距離の平均に入れない() {
        // 距離 7 の顔に、まとめられた空が 1 画素だけ混じる
        let mut v = View::blank(10.0, 10.0, 1.0);
        v.inv.fill(1.0 / 7.0);
        v.inv[42] = 0.0;
        let mut face = vec![0; 100];
        face[42] = u32::MAX;
        let (rise, dist) = heikin(&v, &[0; 100], &face, &[0.5; 100], 1)[0];
        assert!((rise - 0.5).abs() < 1e-4 && (dist - 7.0).abs() < 1e-3);
    }

    #[test]
    fn 広い薄い色の面は薄く摺る() {
        // 絵具の組「夕」
        let inks: [Ink; N] = [(0, 1.0), (2, 0.62), (5, 0.95), (13, 0.85), (2, 2.1)].map(|(k, d)| crate::ink::pigment(k, d).unwrap());
        let order = [KEY, KI, USU, BENI, KOI];
        let (t, table) = (ToRgb::new(), combos(&inks, &order));
        let go = |rgb: [f32; 3], wide: f32| {
            let c = lab(rgb);
            let s = assign(&[Iro { rgb, area: 1.0, fixed: None }], &HashMap::new(), &table, 1.0)[0].1;
            usuku(s, c, c[0], wide, &inks, &order).map(|x| gap2(lab(kasaneru(&t, &inks, &order, x)), c).sqrt())
        };
        // 薄い青灰色・それより少し濃い青灰色・灰色の壁は、もとの色に近く摺れる
        for c in [[0.62, 0.70, 0.76], [0.50, 0.60, 0.68], [0.50, 0.50, 0.50]] {
            assert!(go(c, 0.7).unwrap() < 0.04, "{c:?} {:?}", go(c, 0.7));
            // 狭い所は、今までどおり
            assert!(go(c, 0.1).is_none());
        }
        // 肌・雪・畳は紙の白のまま。濃い青と朱も、そのまま摺る
        for c in [[0.95, 0.86, 0.76], [0.90, 0.92, 0.95], [0.72, 0.60, 0.38], [0.13, 0.26, 0.50], [0.72, 0.12, 0.10]] {
            assert!(go(c, 0.7).is_none(), "{c:?}");
        }
    }

    #[test]
    fn 接した面の前後は画素の刻みで変わらない() {
        // 境目が 2 つの画素の間のどこにあっても、ゆるく引く面が手前
        let (a, b) = (1.5e-5, 2.4e-5);
        for k in 0..=10 {
            let u = k as f32 / 10.0;
            assert_eq!(temae(b * (1.0 - u) - a * u, a, b), Some(true));
            assert_eq!(temae(a * u - b * (1.0 - u), b, a), Some(false));
        }
        // 床に立つ物のように、片方が手前へ出てくる所と、段差のある所は、今までどおり
        assert_eq!(temae(-1e-5, 0.0, -2e-5), None);
        assert_eq!(temae(1e-3, a, b), None);
    }

    #[test]
    fn 小さな粒の跡は後ろの面でつなぐ() {
        // 傾いた面（画面の上でまっすぐ変わる）の前に、手前の粒があった
        let w = 12;
        let men = |i: usize| 1.0 + (i % w) as f32 * 0.05 + (i / w) as f32 * 0.2;
        let ato: Vec<bool> = (0..w * w).map(|i| (4..8).contains(&(i % w)) && (5..9).contains(&(i / w))).collect();
        let mut inv: Vec<f32> = (0..w * w).map(|i| if ato[i] { 9.0 } else { men(i) }).collect();
        umeru(&ato, &vec![1; w * w], w, &mut inv);
        assert!((0..w * w).all(|i| (inv[i] - men(i)).abs() < 1e-5));
    }

    #[test]
    fn 自分で光る物には陰を重ねない() {
        // 強さ k で、色と同じ色に光る素材
        let hi = [0.85, 0.1, 0.04];
        let f = |k: f32| terasu(hi, (0.2126 * hi[0] + 0.7152 * hi[1] + 0.0722 * hi[2]) * k * std::f32::consts::PI);
        assert!(f(30.0) && f(1.0));
        // 光らない物と、陰を和らげるために少しだけ光らせた物には、いつもどおり重ねる
        assert!(!f(0.0) && !f(0.1));
        assert!(!terasu([0.0; 3], 0.0));
    }

    #[test]
    fn plates_reproduce_their_own_color() {
        let inks = [sumi(), ai(0.62), beni(0.95), oudo(0.85), ai(2.1)];
        let t = combos(&inks, &[KEY, KI, USU, BENI, KOI]);
        // 白い物は紙のまま、版で出せる色はその版に
        assert_eq!(nearest(lab([1.0, 1.0, 1.0]), &t, 0), 0);
        for m in [1u32, 2, 4, 8, 5] {
            assert_eq!(nearest(lab(t[m as usize]), &t, 0), m);
        }
        assert_eq!(nearest(lab([0.0; 3]), &t, 4) & 4, 4);
    }

    #[test]
    fn looks_down_only_when_tilted_down() {
        // deg だけ見下ろすカメラから見た、世界の上。透視は、縦の画角がおよそ 27 度、絵の高さが 200 mm
        let see = |persp: bool, deg: f32| {
            let (s, c) = deg.to_radians().sin_cos();
            looks_down(persp, v3(0.0, -s, c), 100.0 - 417.0 * s / c, 200.0)
        };
        for persp in [false, true] {
            assert!(see(persp, 40.0) && see(persp, 80.0));
            assert!(!see(persp, 5.0) && !see(persp, 0.0) && !see(persp, -5.0) && !see(persp, -40.0));
        }
        // 真上から見下ろす平行投影
        assert!(looks_down(false, v3(0.0, -1.0, 0.0), 200.0, 200.0));
    }

    #[test]
    fn cube_has_six_faces_and_smooth_joins() {
        let c = |i: usize| [(i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32];
        let quads = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        let mut pos = vec![];
        for q in quads {
            for k in [0, 1, 2, 0, 2, 3] {
                pos.extend(c(q[k]).map(f32::to_bits));
            }
        }
        let count = |deg: f32| {
            let mut p = parts(&pos, &[0; 12], &[0; 12], deg.to_radians());
            p.sort();
            p.dedup();
            p.len()
        };
        assert_eq!((count(40.0), count(100.0)), (6, 1));
    }
}
