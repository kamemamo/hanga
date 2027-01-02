//! 白黒の木版: 真っ黒な板から始めて、光の当たる所だけを彫り起こす。刀は、丸刀・三角刀・平刀を使い分ける。
//! 灰色は使わない。明るさは、彫り跡と、さらった所に残す山の、太さと間隔だけで出す。刀の向きは、面の向きと光の向きから決める。

use crate::carve::{blur, engrave, visible};
use crate::math::*;
use crate::scene::Stroke;
use crate::view::View;
use rayon::prelude::*;

/// 光をさえぎる物を、早く探すための木。座標は形のまま（カメラの座標ではない）
pub struct Ki {
    nodes: Vec<Node>,
    tri: Vec<([V3; 3], u32)>,
}
/// n が 0 なら枝で、左は次の番号、右は a。そうでなければ葉で、三角形は a から n 個
struct Node {
    lo: V3,
    hi: V3,
    a: u32,
    n: u32,
}

fn each(a: V3, b: V3, f: fn(f32, f32) -> f32) -> V3 {
    v3(f(a.x, b.x), f(a.y, b.y), f(a.z, b.z))
}

fn build(tri: &mut [([V3; 3], u32)], at: usize, out: &mut Vec<Node>) {
    let (mut lo, mut hi) = (v3(f32::MAX, f32::MAX, f32::MAX), v3(f32::MIN, f32::MIN, f32::MIN));
    let (mut cl, mut ch) = (lo, hi);
    for (p, _) in tri.iter() {
        let c = p[0] + p[1] + p[2];
        (cl, ch) = (each(cl, c, f32::min), each(ch, c, f32::max));
        (lo, hi) = p.iter().fold((lo, hi), |s, &p| (each(s.0, p, f32::min), each(s.1, p, f32::max)));
    }
    let me = out.len();
    out.push(Node { lo, hi, a: at as u32, n: tri.len() as u32 });
    if tri.len() <= 4 {
        return;
    }
    out[me].n = 0;
    let s = ch - cl;
    let key = move |t: &([V3; 3], u32)| {
        let c = t.0[0] + t.0[1] + t.0[2];
        if s.x >= s.y && s.x >= s.z { c.x } else if s.y >= s.z { c.y } else { c.z }
    };
    let m = tri.len() / 2;
    tri.select_nth_unstable_by(m, |a, b| key(a).total_cmp(&key(b)));
    let big = tri.len() > 50_000;
    let (l, r) = tri.split_at_mut(m);
    if !big {
        build(l, at, out);
        out[me].a = out.len() as u32;
        build(r, at + m, out);
        return;
    }
    let (mut x, mut y) = (vec![], vec![]);
    rayon::join(|| build(l, at, &mut x), || build(r, at + m, &mut y));
    for v in [x, y] {
        let o = out.len() as u32;
        out[me].a = o; // 右を足したときの番号が残る
        out.extend(v.into_iter().map(|n| Node { a: if n.n == 0 { n.a + o } else { n.a }, ..n }));
    }
}

impl Ki {
    pub fn new(mut tri: Vec<([V3; 3], u32)>) -> Ki {
        let ok = |p: &V3| p.x.is_finite() && p.y.is_finite() && p.z.is_finite();
        tri.retain(|t| t.0.iter().all(ok));
        let mut nodes = vec![];
        if !tri.is_empty() {
            build(&mut tri, 0, &mut nodes);
        }
        Ki { nodes, tri }
    }
    /// o から d の向きに far まで、光がどれだけ通るか。素材ごとの通す割合を掛けていく
    fn pass(&self, o: V3, d: V3, far: f32, thin: &[f32]) -> f32 {
        if self.nodes.is_empty() {
            return 1.0;
        }
        let inv = v3(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
        let side = |lo: f32, hi: f32, o: f32, i: f32| {
            let (a, b) = ((lo - o) * i, (hi - o) * i);
            (a.min(b), a.max(b))
        };
        let (mut st, mut n, mut left) = ([0u32; 64], 1, 1.0f32);
        while n > 0 {
            n -= 1;
            let i = st[n];
            let b = &self.nodes[i as usize];
            let (x, y, z) = (side(b.lo.x, b.hi.x, o.x, inv.x), side(b.lo.y, b.hi.y, o.y, inv.y), side(b.lo.z, b.hi.z, o.z, inv.z));
            if x.0.max(y.0).max(z.0).max(0.0) > x.1.min(y.1).min(z.1).min(far) {
                continue;
            }
            if b.n == 0 {
                (st[n], st[n + 1]) = (b.a, i + 1);
                n += 2;
                continue;
            }
            for (t, m) in &self.tri[b.a as usize..(b.a + b.n) as usize] {
                let (e, g) = (t[1] - t[0], t[2] - t[0]);
                let p = d.cross(g);
                let det = e.dot(p);
                if det == 0.0 {
                    continue;
                }
                let s = o - t[0];
                let u = s.dot(p) / det;
                let q = s.cross(e);
                let v = d.dot(q) / det;
                let r = g.dot(q) / det;
                if !(u >= 0.0 && v >= 0.0 && u + v <= 1.0 && r > 0.0 && r < far) {
                    continue;
                }
                left *= thin[*m as usize];
                if left < 0.02 {
                    return 0.0;
                }
            }
        }
        left
    }
}

/// 光。座標はカメラの座標
#[derive(Clone, Copy, Debug)]
pub struct Hikari {
    /// 0 点、1 サン、2 面、3 スポット
    pub kind: u32,
    /// サンなら光の来る向き
    pub p: V3,
    /// 面とスポットの、照らす向き
    pub n: V3,
    pub e: f32,
    pub r: f32,
    /// スポットの外側と内側の、角度の余弦
    pub cos: (f32, f32),
}
impl Hikari {
    /// q から見た光の向き・距離・さえぎる物がないときの強さ。jit は光の大きさの中のずれ（−1〜1）
    fn at(&self, q: V3, jit: V3) -> (V3, f32, f32) {
        if self.kind == 1 {
            return ((self.p + jit * self.r).unit(), 1e30, self.e);
        }
        let v = self.p + jit * self.r - q;
        let l = v.len().max(1e-6);
        let d = v * (1.0 / l);
        let c = -d.dot(self.n);
        let k = match self.kind {
            2 => c.max(0.0),
            3 => smooth(self.cos.0, self.cos.1.max(self.cos.0 + 1e-4), c),
            _ => 1.0,
        };
        (d, l * 0.98, self.e * k / (l * l).max(self.r * self.r).max(1e-4))
    }
}

/// 画素に写っている面。座標はカメラの座標
pub struct Men {
    pub p: V3,
    /// なめらかな法線と、面そのものの法線
    pub n: V3,
    pub g: V3,
    /// 刀を沿わせる向き。None なら光の向きに沿わせる
    pub a: Option<V3>,
    pub mat: u32,
    /// 波を彫る水面なら、谷 0 から山 1 の高さと、それを明るさに効かせる強さ
    pub yama: Option<(f32, f32)>,
}

pub struct Zai {
    pub rgb: [f32; 3],
    pub thin: bool,
    pub line: bool,
    /// 自分で光る強さ
    pub hikaru: f32,
    /// 0 自動、1 丸刀、2 三角刀、3 平刀
    pub katana: u32,
    /// 質感: 0 線、1 葉、2 木肌、3 石、4 針葉
    pub shitsu: u32,
}

/// 刀ごとの彫り跡。大きさは、丸刀の幅を 1 とする
struct Katana {
    /// 間隔と長さ
    gap: f32,
    long: f32,
    /// 暗い所と明るい所での、間隔に対する太さ
    wide: (f32, f32),
}
/// 質感ごとの彫り跡の番号。刀の続きに並べる
const HA: usize = 4;
const KIHADA: usize = 5;
const ISHI: usize = 6;
const HARI: usize = 7;
const KATANA: [Katana; 8] = [
    Katana { gap: 1.0, long: 1.0, wide: (0.18, 1.42) },
    Katana { gap: 1.0, long: 1.0, wide: (0.18, 1.42) },
    Katana { gap: 0.74, long: 1.9, wide: (0.16, 1.30) },
    Katana { gap: 1.4, long: 0.85, wide: (0.12, 1.42) },
    Katana { gap: 0.92, long: 1.0, wide: (0.42, 1.10) },
    Katana { gap: 0.86, long: 0.8, wide: (0.18, 1.36) },
    Katana { gap: 0.66, long: 1.0, wide: (0.40, 1.30) },
    Katana { gap: 0.62, long: 1.0, wide: (0.34, 1.20) },
];
impl Katana {
    /// 彫り跡の入り（u = 0）から抜き（1）までの、太さの移り変わり
    fn shape(no: usize, u: f32) -> f32 {
        match no {
            // 三角刀: 入りも抜きも、鋭く細い
            2 => (smooth(-0.03, 0.40, u) * smooth(1.02, 0.50, u)).powf(0.8),
            // 平刀: 四角く入って、そのまま止める
            3 => (smooth(-0.02, 0.05, u) * smooth(1.02, 0.90, u)).powf(0.4),
            // 葉: まん中がふくらみ、両端がとがる
            HA => (4.0 * u * (1.0 - u)).max(0.0).powf(0.75),
            // 石: 三角刀の先で、短く欠く
            ISHI => (smooth(-0.15, 0.15, u) * smooth(1.10, 0.6, u)).powf(0.5),
            // 針葉: 根元で太く、先へ細くはらう
            HARI => (smooth(-0.05, 0.22, u) * smooth(1.02, 0.25, u)).powf(0.8),
            // 丸刀: 入りは丸く、抜きは細い
            _ => (smooth(-0.05, 0.18, u) * smooth(1.03, 0.6, u)).powf(0.7),
        }
    }
}

pub struct Set {
    /// 丸刀の幅（mm）
    pub haba: f32,
    /// 黒の量（0〜1）
    pub kuro: f32,
    /// 強弱: 広い面に、彫り残しの黒と、さらった白のまとまりを作る強さ
    pub kyojaku: f32,
    /// 明暗の対比: 暗い物の後ろを白く、明るい物の後ろを黒くする強さ
    pub taihi: f32,
    /// 光の筋: 空に見える日や月から、放射状に彫る強さ
    pub suji: f32,
    /// ワールドからカメラの座標への行列（3 行）。強弱を、場面の中の場所に付けるのに使う
    pub view: [f32; 12],
    /// 手前を荒く、奥を細かく彫る強さ
    pub enkin: f32,
    /// 影の中の明るさ
    pub kage: f32,
    pub sky: u32,
    pub draft: bool,
    /// 板の端を見せるか
    pub frame: bool,
    pub up: V3,
    /// 明暗の基準。なければ、この絵の中で決める
    pub kijun: Option<Kijun>,
}

/// 明暗の基準: 光の基準、空の明るさの基準、光の届く所の割合、白の基準、黒の量に合わせる累乗、まん中の遠さ。
/// アニメでは、1 コマで決めた値をほかのコマでも使う。コマごとに決めると、動いていない所まで彫り直しになる
pub type Kijun = [f32; 6];

/// 画素の区切りの番号のうち、特別なもの
pub const SORA: u32 = u32::MAX;
pub const KASUMI: u32 = u32::MAX - 1;

/// 黒く残す所と、大きくさらう所の境
const KURO: f32 = 0.12;
const SHIRO: f32 = 0.90;
/// これより暗い所は彫らない
const DARK: f32 = 0.07;
/// これより明るい所は、先に広くさらって、細い山だけを残す
const SARAU: f32 = 0.56;

/// さらった所に残った島を、まわりと同じに彫る広さ（mm²）の上限
const SHIMA: f32 = 400.0;

/// 遠近で薄くするとき、縁からこの幅（mm）までで埋まる物を、細い物とみなす
const HOSOI: f32 = 3.0;

/// 流れの向きのすきまを、横の間隔の何分の 1 まで詰めるか
const TSUME: f32 = 1.9;

/// これより明るい所の、彫り跡のすきまを埋める
const UMERU: f32 = 0.1;

/// 傾いた面に付けるまだらの、寝た面に対する強さ
const SHAMEN: f32 = 0.12;

/// いくつもの光の向きを混ぜるとき、強い光をどれだけ重くみるか。大きいほど、光の境が急に替わる
const MAZERU: f32 = 1.5;

/// 手前の物の縁を暗くした分が、線の平均でこれより大きければ、毛とみなす
const KE: f32 = 0.025;

/// 黒い物どうしが重なる所で、前後に何倍離れていれば、光の来る側の縁を彫って分けるか
const CHIKAI: f32 = 1.03;

/// 黒の中で色の境を彫る物の、見えている広さ（mm²）の下限
const CHIISAI: f32 = 12.0;

/// 丸い物とみなす、丸みの強さ。見えている広さの平方根を、丸みの半径で割ったもの（球で 1.77、顔で 0.86）。
/// 比で見るので、紙の大きさが変わっても、同じ物は同じ彫り方になる
const MARUMI: f32 = 0.5;
/// 丸い物の陰を、光の縁からどこまで下げるか。物の差し渡しに対する割合
const KAGE: f32 = 0.48;
/// 丸い物として彫り分ける、いちばん小さい広さ（mm²）
const MARUI: f32 = 100.0;

/// 陰の中で彫る谷の、浅い側と深い側の境（面の折れる角度）
const TANI: (f32, f32) = (0.25, 0.7);

/// 彫り始めの点を選ぶときの、縁からの遠さ（mm）
const HERI: f32 = 6.0;

/// 残した山を、白くさらった所へ抜く長さ（mm）の上限
const NUKI: f32 = 12.0;

/// 残した山を、さらった所の外の、ふつうに彫った所へはみ出させる長さ（mm）の上限。
/// 長くはみ出すと、白い彫り跡の上に黒い山がかぶさって、関係のない所に黒い帯が出る
const HAMI: f32 = 4.0;

/// なめらかな陰影の向き n を、実際の面 g から離れすぎないように抑える。
/// 山や屋根の尖った頂点では n が真上を向き、横からの光が当たらないことになってしまう
fn osaeru(n: V3, g: V3) -> V3 {
    let (c, most) = (n.dot(g), 0.88f32);
    let side = n - g * c;
    if c >= most || side.len() < 1e-6 { n } else { g * most + side.unit() * (1.0 - most * most).sqrt() }
}

/// 空間の中のむら（0〜1）
fn mura(p: V3, seed: u32) -> f32 {
    let z = p.z.floor();
    let t = p.z - z;
    let at = |k: f32| noise(p.x, p.y, seed.wrapping_add(((z + k) as i32 as u32).wrapping_mul(0x9e37)));
    lerp(at(0.0), at(1.0), t * t * (3.0 - 2.0 * t))
}

/// 葉のかたまりの大きさ（mm）
const KATAMARI: f32 = 9.0;

/// いちばん近いかたまりの中心と、そこまでの遠さ、2 番目に近い中心までの遠さ
fn katamari(p: V3) -> (V3, f32, f32) {
    let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let (mut c, mut f1, mut f2) = (p, f32::MAX, f32::MAX);
    for k in 0..27 {
        let (i, j, l) = (x + k % 3 - 1, y + k / 3 % 3 - 1, z + k / 9 - 1);
        let r = |s: u32| hash(i, j, s.wrapping_add((l as u32).wrapping_mul(0x9e37)));
        let q = v3(i as f32 + r(181), j as f32 + r(182), l as f32 + r(183));
        let d = (q - p).len();
        if d < f1 {
            (c, f1, f2) = (q, d, f1);
        } else {
            f2 = f2.min(d);
        }
    }
    (c, f1, f2)
}

/// 画素の数が least 以下の、離れ小島の黒を取る。彫るときに欠けてしまう大きさ。hold にかかる所は残す
fn drop_specks(c: &mut [f32], w: usize, hold: &[f32], least: usize) {
    let mut seen = vec![false; c.len()];
    let (mut stack, mut isle) = (vec![], vec![]);
    for i in 0..c.len() {
        if seen[i] || c[i] < 0.35 {
            continue;
        }
        seen[i] = true;
        stack.push(i);
        isle.clear();
        let mut keep = false;
        while let Some(i) = stack.pop() {
            keep |= hold[i] > 0.0;
            if isle.len() <= least {
                isle.push(i);
            }
            let x = i % w;
            for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (i >= w, i.wrapping_sub(w)), (i + w < c.len(), i + w)] {
                if ok && !seen[j] && c[j] >= 0.35 {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if !keep && isle.len() <= least {
            isle.iter().for_each(|&i| c[i] = 0.0);
        }
    }
}

/// 縁の点を通る円の、中心と半径。円に見えなければ、点の真ん中
fn circle(p: &[(f32, f32)]) -> (f32, f32, f32) {
    let n = p.len().max(1) as f32;
    let (mx, my) = (p.iter().map(|p| p.0).sum::<f32>() / n, p.iter().map(|p| p.1).sum::<f32>() / n);
    let (mut xx, mut xy, mut yy, mut xz, mut yz, mut far) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0f32);
    for p in p {
        let (x, y) = (p.0 - mx, p.1 - my);
        let z = x * x + y * y;
        (xx, xy, yy, xz, yz, far) = (xx + x * x, xy + x * y, yy + y * y, xz + x * z, yz + y * z, far.max(z));
    }
    let (det, far) = (xx * yy - xy * xy, far.sqrt());
    if det > 1e-4 * (xx + yy).powi(2) {
        let (a, b) = ((xz * yy - yz * xy) / det * 0.5, (yz * xx - xz * xy) / det * 0.5);
        let r = (a * a + b * b + (xx + yy) / n).sqrt();
        if r < far * 2.0 {
            return (mx + a, my + b, r);
        }
    }
    (mx, my, far)
}

/// 光る物の縁の点（物ごと）から、日や月と見なすもの（中心・半径・強さ）を選ぶ。masu は升目の大きさ。
/// 花火や星のように、同じくらいの大きさの光がいくつもあるときは、どれも日や月ではない。hoka は、その物のほかに見える光の粒の半径
fn tsuki(rims: &[Vec<(f32, f32)>], masu: f32, hoka: &dyn Fn(usize) -> Vec<f32>, karappo: &dyn Fn(usize, (f32, f32, f32)) -> bool) -> Vec<(f32, f32, f32, f32)> {
    let maru: Vec<(usize, (f32, f32, f32))> = rims
        .iter()
        .enumerate()
        .map(|(k, s)| (k, s, circle(s)))
        // 縁が 1 つの円に乗らないもの（細長い火の粉）と、離れて散らばる小さな光の集まりを除く
        .filter(|&(k, _, c)| !karappo(k, c))
        .filter(|(_, s, c)| s.iter().map(|p| ((p.0 - c.0).hypot(p.1 - c.1) - c.2).abs()).sum::<f32>() / (s.len() as f32) < c.2 * 0.2 + masu * 0.5)
        .map(|(k, _, c)| (k, c))
        .collect();
    let big = maru.iter().fold(0.0f32, |a, c| a.max(c.1.2));
    // 数えるのは、丸い物だけでなく、空に接する光の全部。たまたま丸く見えた火の粉が、少しだけ残っても、まわりの火の粉で分かる
    let haba = |s: &Vec<(f32, f32)>| {
        let (a, b) = s.iter().fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(a, b), p| ((a.0.min(p.0), a.1.min(p.1)), (b.0.max(p.0), b.1.max(p.1))));
        (b.0 - a.0).hypot(b.1 - a.1) / 8f32.sqrt()
    };
    let habas: Vec<f32> = rims.iter().map(haba).collect();
    maru.into_iter()
        .map(|(k, (x, y, r))| {
            // 降る雪のように光の粒がいくつもあるときは、ほとんどの粒より、ずっと大きなものだけが日や月。大きさのばらつく雪の、いちばん大きな粒を月にしない
            let tubu = hoka(k);
            let mure = if tubu.len() >= 8 { smooth(1.8, 2.8, r / rank(tubu, 0.9)) } else { 1.0 };
            let n = habas.iter().filter(|&&h| h > r * 0.5 && h < r * 2.5).count().max(1) as f32;
            (x, y, r, (2.0 / n).powi(2).min(1.0) * smooth(0.3, 0.5, r / big) * mure)
        })
        .filter(|c| c.3 > 0.2)
        .collect()
}

/// 明るさの割合 x に、いくつの累乗を掛ければ、平均の明るさが want になるか
fn gamma(x: &[f32], want: f32) -> f32 {
    let mean = |g: f32| x.iter().map(|&x| level(x, g)).sum::<f32>() / x.len().max(1) as f32;
    let (mut a, mut b) = (0.3f32, 3.0f32);
    for _ in 0..16 {
        let m = (a + b) / 2.0;
        if mean(m) > want { a = m } else { b = m }
    }
    (a + b) / 2.0
}
fn level(x: f32, g: f32) -> f32 {
    // 平らに照らされた絵では、累乗だけでは暗くならないので、全体も下げる
    let x = x * (1.4 / g).min(1.0).sqrt();
    let t = ((x.powf(g) * 1.12 - 0.10 - KURO) / (SHIRO - KURO)).clamp(0.0, 1.0);
    // 中間を減らして、黒と白に寄せる
    lerp(t, t * t * (3.0 - 2.0 * t), 0.7)
}
fn rank(mut v: Vec<f32>, t: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let k = ((v.len() - 1) as f32 * t) as usize;
    *v.select_nth_unstable_by(k, f32::total_cmp).1
}

/// 0, -1, 1, -2, 2 … を、0 からの番号にする
fn ban(k: i32) -> u32 {
    if k < 0 { -k as u32 * 2 - 1 } else { k as u32 * 2 }
}

/// 主版を彫る。残した所（黒）が 1。key は画素の区切り（物と面のまとまり）、fine は木の葉のような細かい面の集まり、
/// inn はカメラの座標から形の座標へ（位置なら 1、向きなら 0 を渡す）
#[allow(clippy::too_many_arguments)]
pub fn hori(
    v: &View,
    men: impl Fn(usize) -> Option<Men> + Sync,
    key: &[u32],
    fine: impl Fn(u32) -> bool + Sync,
    ki: &Ki,
    inn: impl Fn(V3, f32) -> V3 + Sync,
    zai: &[Zai],
    li: &[Hikari],
    bar: &[bool],
    strokes: &[Stroke],
    set: &Set,
) -> (Vec<f32>, Kijun) {
    let (w, h, ppm) = (v.w, v.h, v.ppm);
    let up = set.up;
    let thin: Vec<f32> = zai.iter().map(|m| if m.thin { 0.55 } else { 0.0 }).collect();
    let step = ((if set.draft { 0.6 } else { 0.3 } * ppm) as usize).max(1);
    let (nl, na) = if set.draft { (3, 4) } else { (8, 7) };
    let (gw, gh) = (w.div_ceil(step), h.div_ceil(step));
    let mid = |g: usize| (g / gw * step + step / 2).min(h - 1) * w + (g % gw * step + step / 2).min(w - 1);

    let a = &set.view;
    let world = |p: V3, o: f32| {
        let q = v3(p.x - a[3] * o, p.y - a[7] * o, p.z - a[11] * o);
        v3(a[0] * q.x + a[4] * q.y + a[8] * q.z, a[1] * q.x + a[5] * q.y + a[9] * q.z, a[2] * q.x + a[6] * q.y + a[10] * q.z)
    };
    // 空に見えている、日や月（中心と半径、筋の強さ。紙の上の mm）
    let mut hoshi: Vec<(f32, f32, f32, f32)> = vec![];
    if set.suji > 0.0 && set.sky != 0 {
        // 光る物ごとに、縁の升目の数と、そのうち空に接する所
        let mut rim: std::collections::BTreeMap<u32, (usize, Vec<(f32, f32)>)> = Default::default();
        for g in 0..gw * gh {
            let (i, x, y) = (mid(g), g % gw, g / gw);
            let part = key[i];
            if part >= KASUMI || men(i).is_none_or(|m| zai[m.mat as usize].hikaru <= 0.0) {
                continue;
            }
            for (ok, j) in [(x > 0, g.wrapping_sub(1)), (x + 1 < gw, g + 1), (y > 0, g.wrapping_sub(gw)), (y + 1 < gh, g + gw)] {
                if ok && key[mid(j)] != part {
                    let e = rim.entry(part).or_default();
                    e.0 += 1;
                    if key[mid(j)] == SORA {
                        e.1.push(((i % w) as f32 / ppm, (i / w) as f32 / ppm));
                    }
                }
            }
        }
        // 灯籠の火のように、ほかの物に囲まれた光は数えない
        let (na, rims): (Vec<u32>, Vec<_>) = rim.into_iter().filter(|(_, (n, s))| s.len() >= 6 && s.len() * 3 > *n).map(|(p, (_, s))| (p, s)).unzip();
        // 円の中に、空やほかの光る物が多く見えるなら、1 つの丸い物ではない（重なった火の粉のかたまりなど）。木に隠れて分かれた月は、間が空でない
        let karappo = |k: usize, c: (f32, f32, f32)| {
            let s = step as f32 / ppm;
            let mut nokori: std::collections::BTreeSet<usize> = (0..gw * gh).filter(|&g| key[mid(g)] == na[k]).collect();
            let mut stack: Vec<usize> = nokori.pop_first().into_iter().collect();
            while let Some(g) = stack.pop() {
                let (x, y) = ((g % gw) as i32, (g / gw) as i32);
                for (p, q) in (-1..=1).flat_map(|q| (-1..=1).map(move |p| (x + p, y + q))) {
                    let j = (q * gw as i32 + p) as usize;
                    if p >= 0 && q >= 0 && p < gw as i32 && q < gh as i32 && nokori.remove(&j) {
                        stack.push(j);
                    }
                }
            }
            // いくつにも分かれているなら、空との境は、円の縁だけにあるはず
            let oku = rims[k].iter().filter(|p| (p.0 - c.0).hypot(p.1 - c.1) < c.2 * 0.7).count();
            if !nokori.is_empty() && oku * 10 > rims[k].len() {
                return true;
            }
            let (mut naka, mut sora) = (0, 0);
            for g in 0..gw * gh {
                if (((g % gw) as f32 + 0.5) * s - c.0).hypot(((g / gw) as f32 + 0.5) * s - c.1) < c.2 {
                    let i = mid(g);
                    let hoka = || key[i] < KASUMI && key[i] != na[k] && men(i).is_some_and(|m| zai[m.mat as usize].hikaru > 0.0);
                    let kara = key[i] == SORA || hoka();
                    // 手前で隠している物は、数に入れない
                    (naka, sora) = (naka + (kara || key[i] == na[k]) as usize, sora + kara as usize);
                }
            }
            // ひと続きなら、三日月は残し、曲がった細い光だけを除く
            sora as f32 > naka as f32 * if nokori.is_empty() { 0.9 } else { 0.33 }
        };
        // 空に接する光の粒ひとつずつの、物の番号と半径。物のまとまりは、小さな粒を 1 つに数えるので、粒の大きさが分からない
        let tubu: Vec<(u32, f32)> = {
            let hikaru = |g: usize| key[mid(g)] < KASUMI && men(mid(g)).is_some_and(|m| zai[m.mat as usize].hikaru > 0.0);
            let mut mi: Vec<bool> = (0..gw * gh).map(hikaru).collect();
            let mut v = vec![];
            for s in 0..gw * gh {
                if !std::mem::take(&mut mi[s]) {
                    continue;
                }
                let (part, mut n, mut sora, mut stack) = (key[mid(s)], 0, false, vec![s]);
                while let Some(g) = stack.pop() {
                    n += 1;
                    let (x, y) = (g % gw, g / gw);
                    for (ok, j) in [(x > 0, g.wrapping_sub(1)), (x + 1 < gw, g + 1), (y > 0, g.wrapping_sub(gw)), (y + 1 < gh, g + gw)] {
                        if ok {
                            sora |= key[mid(j)] == SORA;
                            if key[mid(j)] == part && std::mem::take(&mut mi[j]) {
                                stack.push(j);
                            }
                        }
                    }
                }
                if sora {
                    v.push((part, (n as f32 / std::f32::consts::PI).sqrt() * step as f32 / ppm));
                }
            }
            v
        };
        let hoka = |k: usize| tubu.iter().filter(|t| t.0 != na[k]).map(|t| t.1).collect();
        hoshi = tsuki(&rims, step as f32 / ppm, &hoka, &karappo);
    }
    // 顔や手のように、縦にも横にも丸くふくらんだ、明るい色の物
    let marui: std::collections::HashMap<u32, f32> = {
        let v_: Vec<(u32, f32)> = (0..gw * gh)
            .into_par_iter()
            .filter(|&g| key[mid(g)] < KASUMI && !fine(key[mid(g)]))
            .map(|g| {
                let maru = || {
                    let (i, d) = (mid(g), (0.8 * ppm) as usize);
                    let (x, y) = (i % w, i / w);
                    let m = men(i)?;
                    let z = &zai[m.mat as usize];
                    if 0.2126 * z.rgb[0] + 0.7152 * z.rgb[1] + 0.0722 * z.rgb[2] < 0.45 || z.thin || z.hikaru > 0.0 || z.katana > 0 || z.shitsu > 0 {
                        return None;
                    }
                    let eye = if v.cam.persp { m.p.unit() } else { v3(0.0, 1.0, 0.0) };
                    let at = |j: usize| men(j).filter(|_| key[j] == key[i]).map(|m| if m.n.dot(eye) > 0.0 { -m.n } else { m.n });
                    if x < d || y < d || x + d >= w || y + d >= h {
                        return None;
                    }
                    let (a, b, c, e) = (at(i - d)?, at(i + d)?, at(i - d * w)?, at(i + d * w)?);
                    // 紙の上の 1 mm で、面の向きがどれだけ変わるか。帯締めのような丸い棒を除くため、いちばん曲がりのゆるい向きで見る
                    let (p, q, r) = (b.x - a.x, c.z - e.z, ((b.z - a.z) - (e.x - c.x)) * 0.5);
                    let k = ((p + q) * 0.5 - ((p - q) * 0.5).hypot(r)) / 1.6;
                    Some(k)
                };
                (key[mid(g)], maru().unwrap_or(0.0))
            })
            .collect();
        let mut n: std::collections::HashMap<u32, Vec<f32>> = Default::default();
        for (p, k) in v_ {
            n.entry(p).or_default().push(k);
        }
        // 遠くの人の笠や椀のような小さな物は、丸みを彫り分けるほどの広さがない
        // 答えは、陰を下げる広さ（紙の上の mm）
        n.into_iter()
            .map(|(p, k)| (p, (k.len() as f32).sqrt() * step as f32 / ppm, k))
            .filter(|(_, haba, k)| haba * haba > MARUI && k.iter().filter(|&&k| k * haba > MARUMI).count() * 2 > k.len())
            .map(|(p, haba, _)| (p, KAGE * haba))
            .collect()
    };
    // 升目ごとに、届く光・空の開け具合・紙の上の刀の向き・区切り
    struct Masu {
        hi: f32,
        glow: f32,
        open: f32,
        d: (f32, f32),
        /// 紙の上で、いちばん強い光の来る向き
        l: (f32, f32),
        part: u32,
        katana: usize,
        dist: f32,
        /// ワールドでの位置と刀の向き、むらを付けるか
        p: V3,
        q: V3,
        /// 刀の向きの長さが、紙の上で何分の 1 に縮んで見えるか
        chijimi: f32,
        flat: bool,
        /// 面の傾き（寝た面が 0、立った面が 1）
        katamuki: f32,
        /// 面が、いちばん強い光のほうを、どれだけ向いているか
        muku: f32,
        /// いちばん強い光が、さえぎられずにどれだけ届くか（0〜1）
        todoku: f32,
        yama: Option<(f32, f32)>,
    }
    let mut masu: Vec<Masu> = (0..gw * gh)
        .into_par_iter()
        .map(|g| {
            let i = mid(g);
            let (x, y) = ((i % w) as f32 / ppm, (i / w) as f32 / ppm);
            let part = key[i];
            let Some(m) = men(i).filter(|_| part < KASUMI) else {
                // 空: 横にたなびく
                let a = (fbm(x * 0.012 + 0.5, y * 0.05, 31, 3) - fbm(x * 0.012 - 0.5, y * 0.05, 31, 3)) * 0.5;
                let l = 1f32.hypot(a);
                // 日や月があれば、いちばん近いものから放射状に彫る
                let from = hoshi.iter().map(|c| (x - c.0, y - c.1)).min_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)));
                let d = from.filter(|d| part == SORA && d.0.hypot(d.1) > 0.1).map_or((1.0 / l, a / l), |d| (d.0 / d.0.hypot(d.1), d.1 / d.0.hypot(d.1)));
                return Masu { hi: 0.0, glow: 0.0, open: 0.0, d, l: (0.0, 0.0), part: if part < KASUMI { KASUMI } else { part }, katana: 2, dist: 0.0, p: V3::default(), q: V3::default(), chijimi: 1.0, flat: false, katamuki: 0.0, muku: 0.0, todoku: 0.0, yama: None };
            };
            let z = &zai[m.mat as usize];
            let eye = if v.cam.persp { m.p.unit() } else { v3(0.0, 1.0, 0.0) };
            let face = |n: V3| if n.dot(eye) > 0.0 { -n } else { n };
            let (n, gn) = (face(m.n), face(m.g));
            let n = osaeru(n, gn);
            // 自分の面に当たらないように、少し浮かせて調べる
            let e = if v.cam.persp { m.p.len() } else { 1.0 / v.cam.fx * w as f32 };
            let (o, back) = (inn(m.p + gn * (e * 1e-3), 1.0), inn(m.p - gn * (e * 1e-3 + 0.01), 1.0));
            let rnd = |j: u32, k: u32| hash(g as i32, j as i32, k);
            let near: Vec<(V3, f32)> = li.iter().map(|l| l.at(m.p, V3::default())).map(|(d, _, e)| (d, e)).collect();
            let all: f32 = near.iter().map(|l| l.1).sum();
            let (mut hi, mut best, mut todoku) = (0.0, (0.0, up), 0.0);
            // 刀の向きを決める光: 面の向いている側にあるうちで、いちばん強いもの
            let mut muki: (f32, Option<(usize, V3)>) = (0.0, None);
            for (k, l) in li.iter().enumerate() {
                let (d0, e0) = near[k];
                // 刀の向きは、影の中でも、いちばん強い光から決める
                let ichiban = e0 > best.0;
                if ichiban {
                    (best, todoku) = ((e0, d0), 0.0);
                }
                if e0 > muki.0 && (gn.dot(d0) > 0.0 || z.thin) {
                    muki = (e0, Some((k, d0)));
                }
                if e0 <= all * 0.004 {
                    continue;
                }
                let (mut s, mut n_, mut same, mut tooru) = (0.0, 0, (f32::MAX, f32::MIN), 0.0);
                for j in 0..nl {
                    // はじめの数本がみな同じなら、影の縁ではないので、そこでやめる
                    if j == 3 && same.1 - same.0 < 0.01 {
                        break;
                    }
                    n_ += 1;
                    let k = k as u32 * 3;
                    let jit = v3(rnd(j, 401 + k), rnd(j, 402 + k), rnd(j, 403 + k)) * 2.0 - v3(1.0, 1.0, 1.0);
                    let (d, far, e) = l.at(m.p, jit);
                    let c = n.dot(d);
                    if c > 0.0 && gn.dot(d) > 0.0 {
                        let k = ki.pass(o, inn(d, 0.0), far, &thin);
                        same = (same.0.min(k), same.1.max(k));
                        s += c * e * k;
                        tooru += k;
                    } else if c < 0.0 && z.thin {
                        // 障子紙は、裏からの光でも明るい
                        let k = ki.pass(back, inn(d, 0.0), far, &thin);
                        same = (same.0.min(k), same.1.max(k));
                        s -= c * 0.75 * e * k;
                    }
                }
                hi += s / n_ as f32;
                if ichiban {
                    todoku = tooru / n_ as f32;
                }
            }
            let mut open = 0.0;
            for j in 0..na {
                let (a, c) = (rnd(j, 301) * std::f32::consts::TAU, (j as f32 + rnd(j, 302)) / na as f32 * 2.0 - 1.0);
                let r = (1.0 - c * c).max(0.0).sqrt();
                let d = (n + v3(r * a.cos(), r * a.sin(), c) * 0.999).unit();
                open += (0.65 + 0.35 * d.dot(up)) * ki.pass(o, inn(d, 0.0), 1e30, &thin);
            }
            let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            // 素材の濃さは、控えめに効かせる
            let c = lum(z.rgb).clamp(0.02, 0.95).powf(0.45);
            // 面に沿う向きを、紙の上へ写す
            let f = m.g;
            let flat = |q: V3| if fine(part) { q - eye * eye.dot(q) } else { q - f * f.dot(q) };
            // 刀の向きに効く光と、その重さ。いちばん強い光だけで決めると、灯りの受け持ちが替わる所で、彫り跡が「く」の字に折れる
            let kiku: Vec<(usize, V3, f32)> = near
                .iter()
                .enumerate()
                .filter(|(_, (d, e))| *e > 0.0 && (gn.dot(*d) > 0.0 || z.thin))
                .map(|(k, &(d, e))| (k, d, (e / muki.0).powf(MAZERU) - 0.02))
                .filter(|k| k.2 > 0.0)
                .collect();
            let hikari = [muki.1.map_or(best.1, |k| k.1), up, v3(1.0, 0.0, 0.0)].into_iter().map(flat).find(|d| d.len() > 0.06).unwrap_or(up).unit();
            // 向きは裏表を区別しないので、角度を倍にして平均する。soroi は、光の向きのそろい方（1 でみな同じ）
            let (hikari, soroi) = if kiku.len() > 1 {
                let yoko = (if fine(part) { eye } else { f }).cross(hikari);
                let (c, s) = kiku.iter().map(|k| (flat(k.1), k.2)).filter(|k| k.0.len() > 0.06).fold((0.0, 0.0), |a, (d, w)| {
                    let (x, y) = (d.dot(hikari) / d.len(), d.dot(yoko) / d.len());
                    (a.0 + w * (x * x - y * y), a.1 + w * 2.0 * x * y)
                });
                let t = 0.5 * s.atan2(c);
                ((hikari * t.cos() + yoko * t.sin()).unit(), c.hypot(s) / kiku.iter().map(|k| k.2).sum::<f32>())
            } else {
                (hikari, 1.0)
            };
            let d = m.a.map(flat).filter(|a| a.len() > 0.2 && !fine(part)).map_or_else(
                || {
                    // 灯りの近くは、灯りから放射状に彫る。ほかの傾いた面は、水の流れ落ちる向きに彫って、山や屋根の形を見せる
                    let c = &v.cam;
                    let kami = |p: V3| if !c.persp { Some((c.fx * p.x, c.fy * p.z)) } else if p.y > 0.01 { Some((c.fx * p.x / p.y, c.fy * (p.z - c.eye) / p.y)) } else { None };
                    let hosha = kiku.iter().filter(|k| li[k.0].kind != 1).filter_map(|k| Some((kami(li[k.0].p)?, kami(m.p)?, k.2))).map(|(a, b, w)| w * smooth(170.0, 100.0, (a.0 - b.0).hypot(a.1 - b.1) / ppm)).sum::<f32>()
                        / kiku.iter().map(|k| k.2).sum::<f32>().max(1e-9);
                    let sita = up - n * n.dot(up);
                    let naname = sita.len().max((up - gn * gn.dot(up)).len());
                    let k = if fine(part) || z.thin { 0.0 } else { smooth(0.18, 0.42, naname) * (1.0 - hosha) };
                    // 光の向きが食い違って決まらない所も、傾いた面なら、水の流れ落ちる向きに頼る
                    // 丸い物は、光の向きに彫って、丸みに沿わせる
                    let k = if marui.contains_key(&part) { 0.0 } else if fine(part) || z.thin { k } else { k.max(smooth(0.7, 0.3, soroi) * smooth(0.03, 0.12, naname)) };
                    let sita = flat(sita);
                    let sita = if sita.dot(hikari) < 0.0 { -sita } else { sita };
                    let d = hikari * (1.0 - k) + sita * (k / sita.len().max(1e-6));
                    if d.len() > 0.05 { d } else { hikari }
                },
                |a| a,
            );
            let d = d.unit();
            // 細長い物と細かい葉は三角刀、紙と光る物は平刀。道や床のように寝た面は、細長くても丸刀
            let katana = match z.katana {
                // 細かい葉の集まりは、もともと 1 枚ずつ彫っている
                _ if z.shitsu > 0 && !fine(part) => HA - 1 + z.shitsu.min(4) as usize,
                0 if m.a.is_some() && m.g.dot(up).abs() < 0.9 || fine(part) => 2,
                0 if z.thin || z.hikaru > 0.0 => 3,
                0 => 1,
                k => k.min(3) as usize,
            };
            let c_ = &v.cam;
            let kami = |d: V3| {
                let s = if c_.persp { (c_.fx * (d.x * m.p.y - m.p.x * d.y), -c_.fy * (d.z * m.p.y - (m.p.z - c_.eye) * d.y)) } else { (c_.fx * d.x, -c_.fy * d.z) };
                let l = s.0.hypot(s.1).max(1e-9);
                ((s.0 / l, s.1 / l), l / c_.fx / if c_.persp { m.p.y.max(1e-6) } else { 1.0 })
            };
            let (d_, chijimi) = kami(d);
            Masu { hi: hi * c, glow: z.hikaru, open: open / na as f32 * c, d: d_, l: kami(best.1).0, part, katana, dist: v.dist(i), p: world(m.p, 1.0), q: world(d, 0.0), chijimi, flat: !z.thin && z.hikaru <= 0.0 && !fine(part) && !matches!(katana, HA | HARI), katamuki: (up - gn * gn.dot(up)).len(), muku: n.dot(best.1), todoku, yama: m.yama }
        })
        .collect();

    // 光と空の明るさを、この絵の中での割合にする。光がほとんど届かない絵では、空の明るさで彫る
    let body: Vec<&Masu> = masu.iter().filter(|m| m.part < KASUMI).collect();
    // 自分で光る物は、光のすぐそばにあって桁違いに明るいことがあるので、ほかの物だけで基準を決める
    let top = rank(body.iter().filter(|m| m.glow <= 0.0).map(|m| m.hi).filter(|&e| e > 0.0).collect(), 0.97);
    let top = if top > 0.0 { top } else { rank(body.iter().map(|m| m.hi).filter(|&e| e > 0.0).collect(), 0.97) };
    let sky = rank(body.iter().map(|m| m.open).collect(), 0.97).max(0.05);
    let lit = body.iter().filter(|m| m.hi > 0.05 * top).count() as f32 / body.len().max(1) as f32;
    let (top, sky, lit) = set.kijun.map_or((top, sky, lit), |k| (k[0], k[1], k[2]));
    let weak = lerp(1.0, set.kage, smooth(0.02, 0.15, lit));
    let rate = |m: &Masu| {
        let glow = if m.glow > 0.0 { if top > 0.0 { m.glow / top } else { 1.0 } } else { 0.0 };
        glow + weak * m.open / sky + if top > 0.0 { m.hi / top } else { 0.0 }
    };
    let rates: Vec<f32> = body.iter().map(|m| rate(m)).collect();
    let white = set.kijun.map_or_else(|| rank(rates.clone(), 0.92).max(1e-9), |k| k[3]);
    let some: Vec<f32> = rates.iter().step_by((rates.len() / 40_000).max(1)).map(|r| r / white).collect();
    let g = set.kijun.map_or_else(|| gamma(&some, lerp(0.74, 0.02, set.kuro)), |k| k[4]);
    let tone: Vec<f32> = masu
        .iter()
        .enumerate()
        .map(|(k, m)| match m.part {
            KASUMI => 1.0,
            SORA => {
                let i = mid(k);
                let (x, y) = ((i % w) as f32 / ppm, (i / w) as f32 / ppm);
                let t = (y / v.horizon.max(1.0)).clamp(0.0, 1.0);
                let c = fbm(x * 0.012, y * 0.05, 31, 3) - 0.45;
                let base: f32 = match set.sky {
                    0 => 1.0,
                    1 => ((lerp(-0.15, 0.62, t.powf(1.6)) + c * 0.5 * t.min(0.6) - KURO) / (SHIRO - KURO)).clamp(0.0, 1.0),
                    2 => (lerp(0.42, 0.95, t.powf(0.8)) + c * 0.9).clamp(0.12, 1.0),
                    _ => 0.0,
                };
                // 光の筋: 日や月に近いほど明るく、向きごとに濃淡を付ける
                hoshi.iter().fold(base, |t, &(cx, cy, r, k)| {
                    let (dx, dy) = (x - cx, y - cy);
                    let l = dx.hypot(dy).max(1e-3);
                    let far = (l - r).max(0.0) / (r * 2.0 + 14.0);
                    let ray = noise(dx / l * 5.5 + 40.0, dy / l * 5.5 + 40.0, 121) * 0.6 + noise(dx / l * 13.0 + 80.0, dy / l * 13.0 + 80.0, 122) * 0.4;
                    let near = (-far * 0.9).exp();
                    if set.sky == 3 {
                        // 重なる所では、足さずに強いほうを取る
                        return (set.suji * k * near * (0.75 + (ray - 0.5) * 2.2 * (-far * 0.35).exp())).clamp(t, 1.0);
                    }
                    // 明るい空では、暗い帯を挟まないと筋が見えない。帯は日から離れるほど濃くする
                    // 日に近いほど帯を狭めて、くさびの形に尖らせる。同じ幅のまま止めると、端が丸く、筆で塗ったように見える
                    let hosoku = 0.30 * (-far * 1.1).exp();
                    let band = lerp(-1.0, 1.0, smooth(0.36 - hosoku, 0.60 - hosoku, ray));
                    let mid = lerp(t, t.min(0.60), set.suji.min(1.0));
                    let u = mid + set.suji * (near * 0.50 + band * 0.46 * smooth(0.0, 0.5, far) * (-far * 0.12).exp());
                    // 白く抜くのは日のまわりだけで、ほかには細い山を残す
                    let u = u.clamp(0.0, lerp(1.0, 0.93, set.suji.min(1.0) * smooth(0.05, 0.3, far)));
                    if k < 1.0 { lerp(t, u, k) } else { u }
                })
            }
            _ => {
                let t = level(rate(m) / white, g);
                // 波の山を明るく、谷を暗くする
                m.yama.map_or(t, |(y, k)| lerp(t, smooth(0.15, 0.85, y), k))
            }
        })
        .collect();
    let mut tone = tone;
    let half = set.kijun.map_or_else(|| rank(masu.iter().filter(|m| m.part < KASUMI).map(|m| m.dist).collect(), 0.5).max(1e-6), |k| k[5]);
    let kijun = [top, sky, lit, white, g, half];
    // まだらを付ける前の明るさ。本当の影を見分けるのに使う
    let moto = tone.clone();
    // 質感: 葉のかたまりや木肌の割れを、明るさと刀の向きに付ける。形は場面の中の場所で決めるので、視点が変わっても付いてくる
    let mut naka: std::collections::HashMap<u32, Vec<f32>> = Default::default();
    for m in masu.iter().filter(|m| m.katana >= HA) {
        naka.entry(m.part).or_default().push(m.dist);
    }
    let naka: std::collections::HashMap<u32, f32> = naka.into_iter().map(|(p, d)| (p, rank(d, 0.5).max(1e-6))).collect();
    masu.par_iter_mut().zip(tone.par_iter_mut()).filter(|(m, _)| m.katana >= HA).for_each(|(m, t)| {
        // 紙の上の 1 mm が、場面の中でどれだけか。物ごとに、段を付けて決める
        let one = ((if v.cam.persp { naka[&m.part] } else { 1.0 }) / v.cam.fx * ppm).log2();
        let one = ((one * 2.0).round() * 0.5).exp2();
        let mawasu = |d: (f32, f32), a: f32| (d.0 * a.cos() - d.1 * a.sin(), d.0 * a.sin() + d.1 * a.cos());
        match m.katana {
            HA | HARI => {
                let q = m.p * (1.0 / (one * KATAMARI));
                let (c, f1, f2) = katamari(q);
                let o = q - c;
                let o = (a[0] * o.x + a[1] * o.y + a[2] * o.z, -(a[8] * o.x + a[9] * o.y + a[10] * o.z));
                // かたまりの上と、光の来る側を明るくする
                let l = (m.l.0 * 0.6, m.l.1 * 0.6 - 0.7);
                let n = l.0.hypot(l.1).max(1e-3);
                let l = (l.0 / n, l.1 / n);
                let s = o.0 * l.0 + o.1 * l.1;
                let sukima = smooth(0.02, 0.20, f2 - f1);
                // 黒く沈んだ木でも、ところどころのかたまりの上だけは、葉を少し彫る
                let sukoshi = 0.34 * smooth(-0.15, 0.20, s) * smooth(0.50, 0.58, mura(c * 0.55, 171));
                *t = (*t * lerp(0.22, 1.35, smooth(-0.35, 0.35, s))).min(0.86).max(sukoshi) * sukima;
                // 葉は、かたまりの根元から開く
                let d = (o.0 + l.0 * 0.55, o.1 + l.1 * 0.55);
                let n = d.0.hypot(d.1).max(1e-3);
                let yure = mura(m.p * (1.0 / (one * 2.2)), 172) - 0.5;
                m.d = if m.katana == HA {
                    mawasu((d.0 / n, d.1 / n), yure * 2.0)
                } else {
                    // 針葉は、左右へ少し開きながら、下へ垂れる
                    mawasu((0.0, 1.0), -(o.0 * 1.3).clamp(-0.8, 0.8) + yure * 0.9)
                };
            }
            KIHADA => {
                // 長さに沿って伸ばしたむらの、まん中の値の所を割れ目にする
                let p = (m.p - m.q * (m.p.dot(m.q) * 0.87)) * (1.0 / one);
                let ware = (mura(p * (1.0 / 4.2), 173) - 0.5).abs().min((mura(p * (1.0 / 2.6), 174) - 0.5).abs() * 1.6);
                // むらの変わり方がゆるい所では割れ目が広がって、黒いしみに見えるので、細くして、中にも少し彫りを残す
                *t *= lerp(0.38, 1.0, smooth(0.005, 0.055, ware));
                m.d = mawasu(m.d, (mura(p * (1.0 / 5.0), 175) - 0.5) * 0.9);
            }
            _ => {
                let p = m.p * (1.0 / one);
                let n = mura(p * (1.0 / 4.0), 176) - 0.5;
                // 白く飛んだ所にも、ところどころにざらつきを残す
                *t = (*t * (1.0 - 0.45 * smooth(0.05, 0.25, n)) + n * 1.2 * *t * (1.0 - *t)).clamp(0.0, 1.0);
                m.d = mawasu(m.d, (mura(p * (1.0 / 1.6), 177) - 0.5) * 1.6);
            }
        }
    });
    let masu = masu;
    // 広い面には、彫り残しとさらいのまとまりを作る。刀の流れに沿って伸びた形にする
    if set.kyojaku > 0.0 {
        let mut area: std::collections::HashMap<u32, f32> = Default::default();
        for m in &masu {
            *area.entry(m.part).or_default() += (step as f32 / ppm).powi(2);
        }
        tone.par_iter_mut().enumerate().for_each(|(k, t)| {
            let m = &masu[k];
            if m.part >= KASUMI || !m.flat || m.katana >= HA || *t <= 0.0 {
                return;
            }
            // 場面の中の場所に付ける。紙の上でおよそ 22 mm の大きさを、2 倍ごとの段で選んで混ぜる。奥ほど細かい
            let one = if v.cam.persp { m.dist.max(1e-6) / v.cam.fx } else { 1.0 / v.cam.fx } * ppm;
            let e = (one * 22.0 * if v.cam.persp { (half / m.dist.max(1e-6)).sqrt().clamp(0.5, 1.6) } else { 1.0 }).max(1e-9).log2();
            // 幹や柱のような細長い物では、長さに沿って、うんと伸ばす
            // 奥行きの向きに彫る斜面では、まだらが紙の上で横長につぶれて、横の段に見えるので、縮む分だけ伸ばす
            let long = if m.katana == 2 { 0.75 } else { 0.2 / m.chijimi.clamp(0.2, 1.0) };
            let n = |e: f32| {
                let k = (-e).exp2();
                // 刀の流れに沿って何点か見て、その平均をとる
                (-3..=3).map(|j| m.p * k + m.q * (j as f32 * long)).map(|p| mura(p, 131) * 0.68 + mura(p * 2.03, 148) * 0.32).sum::<f32>() / 7.0
            };
            let n = lerp(n(e.floor()), n(e.floor() + 1.0), smooth(0.2, 0.8, e - e.floor()));
            // 屋根や山の斜面、幹のように傾いた面は、刀の流れで形を見せる。まだらを強く付けると、しみや汚れに見える
            let big = smooth(600.0, 5000.0, area[&m.part]) * lerp(1.0, SHAMEN, smooth(0.18, 0.42, m.katamuki));
            // 中くらいの明るさの所ほど大きく動かす。真っ黒と真っ白は動かさない
            *t = (*t + set.kyojaku * big * (n - 0.5) * 3.4 * 4.0 * *t * (1.0 - *t)).clamp(0.0, 1.0);
        });
    }
    // すっかり黒くなった大きな物も、光を受けていれば、いちばん明るい所だけを細く彫って、丸みを見せる
    let mut parts: std::collections::HashMap<u32, Vec<usize>> = Default::default();
    for (k, m) in masu.iter().enumerate().filter(|(_, m)| m.part < KASUMI) {
        parts.entry(m.part).or_default().push(k);
    }
    let least = (150.0 * (ppm / step as f32).powi(2)) as usize;
    for at in parts.values().filter(|a| a.len() > least) {
        let of = |t: f32| rank(at.iter().map(|&k| masu[k].hi).collect(), t);
        let (half, best) = (of(0.5), of(0.98));
        // 平らに照らされた物は、丸みを見せる要がない
        if rank(at.iter().map(|&k| tone[k]).collect(), 0.98) < 0.15 && best > 0.01 * top && half < 0.7 * best {
            for &k in at {
                tone[k] = tone[k].max(0.24 * smooth(0.5, 1.0, masu[k].hi / best));
            }
        }
    }
    // 光のざらつきを、同じ区切りの中だけでならす
    let near = |g: usize, r: i32| {
        let (x, y) = ((g % gw) as i32, (g / gw) as i32);
        (-r..=r).flat_map(move |b| (-r..=r).map(move |a| (a, b))).filter_map(move |(a, b)| {
            let (p, q) = (x + a, y + b);
            (p >= 0 && q >= 0 && p < gw as i32 && q < gh as i32).then(|| ((a as f32).hypot(b as f32), q as usize * gw + p as usize))
        })
    };
    let blur_in = |a: &[f32]| -> Vec<f32> {
        (0..gw * gh)
            .into_par_iter()
            .map(|g| {
                let (s, n) = near(g, if set.draft { 1 } else { 2 }).filter(|&(_, j)| masu[j].part == masu[g].part).fold((0.0, 0.0), |s, (_, j)| (s.0 + a[j], s.1 + 1.0));
                s / n
            })
            .collect()
    };
    // 下描きは光を調べる本数が少なくて明るさがざらつき、白い壁に雨のような線が出るので、多めにならす
    let tone = (0..if set.draft { 3 } else { 1 }).fold(tone, |a, _| blur_in(&a));
    // 丸い物の肌は、筋で陰を付けると、ひげに見える。筋を入れず、白い面と黒い面だけで彫る。
    // 光の回り込む所までを白くさらい、陰は、頬の外側やあごの下へ下げる
    let tone = if marui.is_empty() {
        tone
    } else {
        let mm = ppm / step as f32;
        let t: Vec<f32> = (0..gw * gh)
            .into_par_iter()
            .map(|g| {
                let m = &masu[g];
                let Some(&haba) = marui.get(&m.part) else { return tone[g] };
                // 光のほうを向いているのに暗いのは、髪や傘の落とす影。縁をそのまま残す
                // 光がそのまま届いていて、斜めに受けるぶん暗いだけの所は、影ではない
                let todoku = near(g, 2).filter(|&(_, j)| masu[j].part == m.part).map(|(_, j)| masu[j].todoku).fold(1.0, f32::min);
                let k = smooth(0.62, 0.52, m.muku).max(smooth(0.8, 1.0, todoku));
                if tone[g] >= 0.5 || k <= 0.0 {
                    return smooth(0.3, 0.5, tone[g]);
                }
                // 光の来るほうへ面をたどって、明るい所までの遠さを見る。目鼻の線はまたぐ。輪郭のそばではすぐ外へ出るので、左右に振った向きも見る
                let (x, y) = ((g % gw) as f32, (g / gw) as f32);
                let tooi = (-3..=3)
                    .filter_map(|a| {
                        let (si, co) = (a as f32 * 0.35).sin_cos();
                        let l = (m.l.0 * co - m.l.1 * si, m.l.0 * si + m.l.1 * co);
                        (1..((haba + 2.0) * mm) as usize).find(|&r| {
                            let (p, q) = ((x + l.0 * r as f32).round(), (y + l.1 * r as f32).round());
                            p >= 0.0 && q >= 0.0 && p < gw as f32 && q < gh as f32 && {
                                let j = q as usize * gw + p as usize;
                                masu[j].part == m.part && tone[j] >= 0.5
                            }
                        })
                    })
                    .min();
                let r = tooi.map_or(f32::MAX, |r| r as f32 / mm) + (noise(x / mm * 0.25, y / mm * 0.25, 78) - 0.5) * 0.8;
                smooth(haba + 0.4, haba - 0.4, r) * k
            })
            .collect();
        blur_in(&t).into_iter().zip(&tone).zip(&masu).map(|((a, &b), m)| if marui.contains_key(&m.part) { a } else { b }).collect()
    };
    let large: std::collections::HashSet<u32> = parts.iter().filter(|(_, a)| a.len() > least / 2).map(|(&p, _)| p).collect();
    // 手前の物のすぐ後ろは暗く残して、輪郭線なしで前後を分ける
    let r = (2.2 * ppm / step as f32).max(1.0);
    let inv: Vec<f32> = (0..gw * gh).map(|g| if v.cam.persp { v.inv[mid(g)] } else { 1.0 / v.dist(mid(g)).max(1e-3) }).collect();
    // 明るくさらう面は、手前の物を立てるときも、ここまでしか暗くしない。黒い帯にすると、彫り跡の端が並んで毛羽立って見えるので、
    // 残す山を太らせるだけにする。境の線は別に残る
    let nokosu: Vec<f32> = tone.iter().zip(&masu).map(|(&t, m)| match m.part < KASUMI {
        true if m.flat => 0.63 * smooth(0.62, 0.78, t),
        // 障子紙は、桟と桟の間が黒いこぶになるので、白いままにする
        true if m.katana == 3 && m.glow <= 0.0 => 0.86 * smooth(0.62, 0.78, t),
        _ => 0.0,
    }).collect();
    // 明暗の対比: 暗い物の後ろは広く明るく、明るい物の後ろは広く暗くして、形を立てる
    let mae = tone.clone();
    let tone: Vec<f32> = if set.taihi > 0.0 {
        let reach = 20.0 * ppm / step as f32;
        let fan: Vec<(f32, i32, i32)> = (0..32 * 12)
            .map(|k| {
                let (a, l) = ((k % 32) as f32 / 32.0 * std::f32::consts::TAU + (k / 32) as f32 * 0.13, (((k / 32) as f32 + 1.0) / 12.0).powf(1.4));
                (l, (a.cos() * l * reach).round() as i32, (a.sin() * l * reach).round() as i32)
            })
            .collect();
        let shift: Vec<f32> = (0..gw * gh)
            .into_par_iter()
            .map(|g| {
                let me = &masu[g];
                // 真っ黒な夜空と、さらった空と霞、葉のような細かい物は、そのまま
                if me.part == KASUMI || me.part == SORA && matches!(set.sky, 0 | 3) || me.part < KASUMI && fine(me.part) || me.part < KASUMI && !me.flat {
                    return 0.0;
                }
                let back = if me.part == SORA { 0.0 } else { inv[g] };
                let (x, y) = ((g % gw) as i32, (g / gw) as i32);
                let (mut s, mut n, mut top, mut all) = (0.0, 0.0, 0.0f32, 0.0);
                for &(l, a, b) in &fan {
                    all += (1.0 - l).max(0.05).powi(2);
                    let (p, q) = (x + a, y + b);
                    if p < 0 || q < 0 || p >= gw as i32 || q >= gh as i32 {
                        continue;
                    }
                    let j = q as usize * gw + p as usize;
                    if masu[j].part != me.part && inv[j] > back * 1.25 + 1e-9 && large.contains(&masu[j].part) {
                        let k = (1.0 - l).max(0.05).powi(2);
                        (s, n, top) = (s + k * tone[j], n + k, top.max(1.0 - l));
                    }
                }
                if n == 0.0 {
                    return 0.0;
                }
                let (of, t) = (s / n, tone[g]);
                let k = set.taihi * smooth(0.0, 1.0, top) * smooth(0.02, 0.22, n / all);
                // 後ろを、手前と逆の明るさへ寄せる
                k * if of < 0.35 { (0.55 + 0.4 * t - t).max(0.0) * smooth(0.35, 0.12, of) * smooth(0.04, 0.22, t) } else { (0.16 - t).min(0.0) * 0.75 * smooth(0.35, 0.65, of) }
            })
            .collect();
        blur_in(&shift)
            .iter()
            .zip(&tone)
            .zip(&nokosu)
            .map(|((d, t), &k)| (t + d).clamp(k, 1.0))
            .collect()
    } else {
        tone
    };
    // 遠近: 明るい空の絵では、奥の物ほど彫りを増やして、空の明るさへ近づける。夜の絵では、奥の物ほど彫りを減らして、闇へ沈める。
    // 空のほとんど見えない部屋の中の絵では、そのまま
    let akarusa = match set.sky {
        0 => 0.70,
        1 => 0.42,
        _ => 0.64,
    };
    let hiraki = masu.iter().filter(|m| m.part >= KASUMI).count() as f32 / masu.len().max(1) as f32;
    let k = if v.cam.persp { set.enkin.min(1.5) * smooth(0.02, 0.12, hiraki) } else { 0.0 };
    // 対比で明るくした分。空は、もとから 1 つの彫り方でならしているので数えない
    let mut ageta: Vec<f32> = tone.iter().zip(&mae).zip(&masu).map(|((t, m), c)| if c.part < KASUMI { (t - m).max(0.0) } else { 0.0 }).collect();
    // 手前の物の縁を残すかどうかは、薄くする前の明るさで決める。薄くした後で見ると、電柱の根元に黒いこぶが付く
    let usumae = tone.clone();
    // 遠近で淡くした絵の、電線や電柱のような細い物
    let mut hosomono: std::collections::HashMap<u32, f32> = Default::default();
    let tone: Vec<f32> = if k > 0.0 {
        // 明るい空の下でも、空の見えない部屋の中は霞まない。軒や幹の陰まで除かないように、物ごとに、いちばん開けた所で決める。葉の茂みは、奥まで外とみなす
        let soto: std::collections::HashMap<u32, f32> = parts.iter().map(|(&p, a)| (p, if set.sky == 3 || matches!(masu[a[0]].katana, HA | HARI) { 1.0 } else { smooth(0.15, 0.4, rank(a.iter().map(|&g| masu[g].open).collect(), 0.95) / sky) })).collect();
        let oku: Vec<f32> = masu
            .iter()
            .map(|m| {
                if m.part >= KASUMI || m.glow > 0.0 {
                    return 0.0;
                }
                // 葉は、かたまりの黒を残す
                let far = smooth(0.15, 1.5, (m.dist.max(1e-6) / half).log2()) * if fine(m.part) || matches!(m.katana, HA | HARI) { 0.9 } else { 1.44 };
                (k * far).min(0.95) * soto[&m.part]
            })
            .collect();
        let oku = blur_in(&oku);
        if set.sky == 3 {
            tone.iter().zip(&oku).map(|(t, k)| t * (1.0 - 0.4 * k)).collect()
        } else {
            // 薄くした所では、対比の差も、その分だけ縮んでいる
            ageta.iter_mut().zip(&oku).zip(&tone).filter(|(_, t)| **t < akarusa).for_each(|((a, k), _)| *a *= 1.0 - k);
            let usui: Vec<f32> = tone.iter().zip(&oku).map(|(&t, k)| t + (akarusa - t).max(0.0) * k).collect();
            // 電柱や杭のような細い物は、後ろの面と同じ明るさになると埋もれるので、後ろより必ず暗く残す
            let ushiro: Vec<Option<f32>> = (0..gw * gh)
                .into_par_iter()
                .map(|g| {
                    if masu[g].part >= KASUMI {
                        return None;
                    }
                    let (s, n) = near(g, (HOSOI * ppm / step as f32) as i32).filter(|&(_, j)| masu[j].part != masu[g].part && inv[j] * 1.1 < inv[g]).fold((0.0, 0.0), |s, (_, j)| (s.0 + usui[j], s.1 + 1.0));
                    (n > 0.0).then(|| s / n)
                })
                .collect();
            let kagiri: std::collections::HashMap<u32, (f32, f32)> = parts
                .iter()
                .filter(|(_, a)| !matches!(masu[a[0]].katana, HA | HARI))
                .map(|(&p, a)| {
                    let u: Vec<f32> = a.iter().filter(|&&g| oku[g] > 0.0).filter_map(|&g| ushiro[g]).collect();
                    let hosoi = smooth(0.6, 0.95, u.len() as f32 / a.len() as f32);
                    // 後ろが空と茂みに分かれるなら、明るいほうに合わせる
                    (p, (hosoi, if u.is_empty() { 1.0 } else { rank(u, 0.7) - 0.35 }))
                })
                .collect();
            hosomono = kagiri.keys().map(|&p| (p, smooth(0.6, 0.95, parts[&p].iter().filter(|&&g| ushiro[g].is_some()).count() as f32 / parts[&p].len() as f32))).collect();
            (0..gw * gh)
                .map(|g| match kagiri.get(&masu[g].part) {
                    Some(&(hosoi, t)) => lerp(usui[g], usui[g].min(t.max(tone[g])), hosoi),
                    None => usui[g],
                })
                .collect()
        }
    } else {
        tone
    };
    // 遠近で暗くした割合
    let shizumi: Vec<f32> = tone.iter().zip(&usumae).map(|(t, m)| (t / m.max(1e-3)).min(1.0)).collect();
    // 明るい所に落ちる細い影は、山を太らせて彫るとはしごのように途切れるので、彫らずに黒い形のまま残す
    let hiroku = {
        let (mut s, mut a) = (vec![0.0f32; gw * gh], vec![0.0f32; gw * gh]);
        for g in 0..gw * gh {
            if masu[g].part < KASUMI && masu[g].flat {
                (s[g], a[g]) = (moto[g], 1.0);
            }
        }
        let k = 2.6 * ppm / step as f32;
        let (s, a) = (blur(&s, gw, gh, k), blur(&a, gw, gh, k));
        move |g: usize| if a[g] > 1e-3 { s[g] / a[g] } else { 0.0 }
    };
    // 1 つの小さな影の中で、細い先だけが黒く、まん中が縞になると、墨の飛び散りに見える。細い所の多い影は、全体を黒い形で残す
    // ひと続きの影ごとに決めると、影どうしがつながった瞬間に入れ替わってアニメがちらつくので、まわりの影の細さをならして決める
    let hitokage: Vec<f32> = {
        // 中くらいの明るさの面では、光のざらつきを影と取り違えて斑点になるので、ならした明るさで見て、まわりよりはっきり暗い所だけを数える
        let nara = blur_in(&blur_in(&moto));
        let kage: Vec<f32> = nara.iter().zip(&masu).map(|(&t, m)| if m.part < KASUMI && m.flat { smooth(0.47, 0.37, t) } else { 0.0 }).collect();
        let hosoi: Vec<f32> = kage.iter().enumerate().map(|(g, k)| k * smooth(0.45, 0.65, hiroku(g)) * smooth(0.12, 0.28, hiroku(g) - nara[g])).collect();
        let k = 4.0 * ppm / step as f32;
        blur(&hosoi, gw, gh, k).iter().zip(&blur(&kage, gw, gh, k)).zip(&kage).map(|((h, a), k)| if *a > 1e-3 { k * smooth(0.2, 0.4, h / a) } else { 0.0 }).collect()
    };
    let tone: Vec<f32> = tone.iter().enumerate().map(|(g, &t)| if masu[g].part < KASUMI && masu[g].flat { t * (1.0 - (smooth(0.55, 0.75, hiroku(g)) * smooth(0.5, 0.3, moto[g])).max(hitokage[g])) } else { t }).collect();
    let tone: Vec<f32> = (0..gw * gh)
        .into_par_iter()
        .map(|g| {
            let me = masu[g].part;
            if tone[g] <= 0.0 || me == KASUMI || me == SORA && set.sky == 0 {
                return tone[g];
            }
            let back = if me == SORA { 0.0 } else { inv[g] };
            let d = near(g, r as i32)
                // 明るい空の日は、まわりを暗くしなくても、境の線で立つ。暗くすると、黒い輪がはまって見える
                .filter(|&(_, j)| !(me == SORA && set.sky != 3 && masu[j].glow > 0.0 && tone[g] > 0.4))
                .filter(|&(_, j)| masu[j].part != me && masu[j].part < KASUMI && inv[j] > back * 1.25 + 1e-9)
                // 暗い物の後ろが明るければ、縁を残さなくても前後が分かれる
                // 杭や電柱のような細い物も、後ろが明るければ黒い線で立つ。縁を残すと、杭のまわりに黒い塊が付く
                .fold(1.0f32, |d, (l, j)| {
                    // 日の当たる地面では、対比が弱くても残さない。残すと、壁や柱のわきに黒いこぶが並ぶ
                    let hinata = if me < KASUMI && masu[g].flat { smooth(0.55, 0.65, moto[g]) } else { 0.0 };
                    let kurai = set.taihi.min(1.0).max(hinata) * smooth(0.25, 0.05, usumae[j].min(tone[j])) * smooth(0.08, 0.3, tone[g]);
                    let hosoi = if bar[mid(j)] { smooth(0.55, 0.7, tone[g]) } else { 0.0 };
                    // 淡い山の前の電線も、後ろより暗く残してあるので、それだけで立つ。縁を残すと、電線よりずっと太い黒い帯になる
                    let hosoi = hosoi.max(hosomono.get(&masu[j].part).map_or(0.0, |k| k * smooth(0.12, 0.28, tone[g] - tone[j])));
                    d.min((l / r).max(kurai).max(hosoi))
                });
            // 明るい空では、境だけを細く残す
            (tone[g] * smooth(0.15, 1.0, if me == SORA && set.sky == 2 { (d * 2.5).min(1.0) } else { d })).max(nokosu[g].min(tone[g]))
        })
        .collect();

    let cell_at = |x: f32, y: f32| (x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32).then(|| (y as usize / step) * gw + x as usize / step);
    // 一面に明るい、光る物（日や灯りの面）は、彫り跡を残さずにさらう
    let sarau: std::collections::HashSet<u32> =
        parts.iter().filter(|(_, a)| masu[a[0]].glow > 0.0 && masu[a[0]].katana == 3 && rank(a.iter().map(|&k| tone[k]).collect(), 0.3) > 0.85).map(|(&p, _)| p).collect();
    let blank = |p: u32| p == KASUMI || p == SORA && set.sky == 0 || sarau.contains(&p);
    // 刀は、物の境で止める。境は、手で彫ったように少しゆれる
    let bound: Vec<u32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let at = |s: u32| (noise(x / ppm * 0.45, y / ppm * 0.45, s) - 0.5) * 0.5 * ppm;
            let (p, q) = ((x + at(95)).round().clamp(0.0, w as f32 - 1.0), (y + at(96)).round().clamp(0.0, h as f32 - 1.0));
            key[q as usize * w + p as usize]
        })
        .collect();
    let mut one = vec![0.0f32; w * h];
    // 彫り跡。升目に入れて、ほかの彫り跡に近すぎないかを調べる
    // 手前の物は荒く、奥の物は細かく彫る
    let size: Vec<f32> = masu
        .iter()
        // 石の突き跡は、近くの物でも大きくしない。大きいと、葉をまぶしたように見える
        .map(|m| KATANA[m.katana].gap * if m.katana == ISHI { 1.0 } else if m.part < KASUMI && v.cam.persp { (half / m.dist.max(1e-6)).powf(0.45 * set.enkin).clamp(0.7, 1.7) } else { 1.0 })
        .collect();
    let gap = |t: f32, g: usize| set.haba * ppm * size[g] * lerp(1.22, 0.96, smooth(0.05, 0.8, t)) * lerp(1.0, 1.25, smooth(0.8, 1.0, t));
    let cell = set.haba * ppm * 1.35 * size.iter().copied().fold(0.5, f32::max);
    let (cw, ch) = ((w as f32 / cell) as usize + 1, (h as f32 / cell) as usize + 1);
    let mut drawn: Vec<Vec<(f32, f32, u32)>> = vec![vec![]; cw * ch];
    // 刀の流れの向きには、ほかの彫り跡の端の近くまで詰めてよい。離すと、すきまが黒い粒になって残る
    let clear = |drawn: &[Vec<(f32, f32, u32)>], x: f32, y: f32, part: u32, r: f32| {
        let m = &masu[((y as usize / step) * gw + x as usize / step).min(gw * gh - 1)];
        let (d, tsume) = (m.d, if m.katana == 3 { 1.0 } else { TSUME });
        let (cx, cy) = ((x / cell) as usize, (y / cell) as usize);
        (cy.saturating_sub(1)..(cy + 2).min(ch))
            .all(|b| (cx.saturating_sub(1)..(cx + 2).min(cw)).all(|a| drawn[b * cw + a].iter().all(|q| q.2 != part || ((q.0 - x) * d.1 - (q.1 - y) * d.0).powi(2) + (((q.0 - x) * d.0 + (q.1 - y) * d.1) * tsume).powi(2) >= r * r)))
    };
    let st = 0.25 * ppm;
    // すでに彫った隣の列までの、横の間（画素）
    let tonari = |drawn: &[Vec<(f32, f32, u32)>], x: f32, y: f32, part: u32, r: f32| {
        let d = masu[((y as usize / step) * gw + x as usize / step).min(gw * gh - 1)].d;
        let (cx, cy) = ((x / cell) as usize, (y / cell) as usize);
        (cy.saturating_sub(1)..(cy + 2).min(ch)).flat_map(|b| (cx.saturating_sub(1)..(cx + 2).min(cw)).map(move |a| b * cw + a)).flat_map(|k| &drawn[k]).fold(r, |r, q| {
            let (u, v) = (((q.0 - x) * d.0 + (q.1 - y) * d.1).abs(), ((q.0 - x) * d.1 - (q.1 - y) * d.0).abs());
            if q.2 == part && u < st * 2.0 { r.min(v) } else { r }
        })
    };
    // 始める所は、紙の上の mm で決めた升目から、でたらめな順に選ぶ
    let s = set.haba * 0.5;
    let (sw, sh) = ((w as f32 / ppm / s) as i32 + 1, (h as f32 / ppm / s) as i32 + 1);
    let mut seeds: Vec<(f32, i32, i32)> = (0..sw * sh).map(|k| (hash(k % sw, k / sw, 61), k % sw, k / sw)).collect();
    seeds.par_sort_by(|a, b| a.partial_cmp(b).unwrap());
    // 刀の幅を変えたら、彫り跡の長さも合わせて変える
    let unit = set.haba / 1.15;
    let mut white = vec![0.0f32; w * h];
    // 明るい所は、白を彫り重ねると黒いかけらが散らかるので、残す山のほうを彫り跡と同じ流れの線で決める
    // 境が細かく入り組まないように、ならした明るさで分ける
    let nada = (0..if set.draft { 2 } else { 6 }).fold(tone.clone(), |a, _| blur_in(&a));
    let dekiru = |g: usize| !blank(masu[g].part) && !matches!(masu[g].katana, HA | HARI) && !(masu[g].part < SORA && fine(masu[g].part)) && tone[g] > SARAU - 0.15;
    // 対比で明るくしたから境を超えただけの所は、さらわずに、まわりと同じ彫り跡を太らせる。そこだけ彫り方が変わると、白い紙を切って貼ったように見える
    let jika = (0..if set.draft { 2 } else { 6 }).fold(tone.iter().zip(&ageta).map(|(t, a)| t - a).collect::<Vec<f32>>(), |a, _| blur_in(&a));
    let mut a: Vec<f32> = (0..gw * gh).map(|g| (dekiru(g) && nada[g] > SARAU && (ageta[g] <= 0.0 || jika[g] > SARAU)) as u8 as f32).collect();
    // 細い枝や角を丸めてから、小さな島をまわりに合わせる。影のようにはっきり暗い所は残す
    a = (0..if set.draft { 2 } else { 4 }).fold(a, |a, _| blur_in(&a)).iter().enumerate().map(|(g, &a)| (dekiru(g) && a > 0.5) as u8 as f32).collect();
    let least = (8.0 * (ppm / step as f32).powi(2)) as usize;
    drop_specks(&mut a, gw, &vec![0.0; gw * gh], least);
    // 境をわずかに超えただけの島は、まわりと明るさが変わらないのに彫り方だけが変わり、輪の跡に見えるので、さらわない
    drop_specks(&mut a, gw, &jika.iter().map(|&t| (t > SARAU + 0.10) as u8 as f32).collect::<Vec<_>>(), usize::MAX);
    let mut b: Vec<f32> = a.iter().map(|a| 1.0 - a).collect();
    drop_specks(&mut b, gw, &(0..gw * gh).map(|g| !dekiru(g) as u8 as f32).collect::<Vec<_>>(), least);
    // さらった所に囲まれた島のうち、物の面の、影ほど暗くないものは、短くて刀の跡が入らず、黒いしみになって残る。まわりの線を太らせて、そのまま通す
    let mae = b.clone();
    drop_specks(&mut b, gw, &(0..gw * gh).map(|g| (!masu[g].flat || nada[g] < SARAU - 0.20) as u8 as f32).collect::<Vec<_>>(), (SHIMA * (ppm / step as f32).powi(2)) as usize);
    let shima: Vec<bool> = mae.iter().zip(&b).map(|(a, b)| a > b).collect();
    // 影と影の間の細い明るい帯は、刀の向きと交わると、短い跡が縫い目のように並ぶので、ひと続きにさらう
    // 垣根のすきまのような小さな所まで拾うと、かえって散らかるので、ならしてから、広さのある帯だけにする
    // 影かどうかは、同じ面の中だけで見る。手前の暗い柱まで影に数えると、柱の両脇の地面に白い塊ができる
    let nagasa = 2.6 * ppm / step as f32;
    let kage_no_aida = |g: usize| {
        let (s, a) = near(g, (nagasa * 2.0) as i32).filter(|&(_, j)| masu[j].part == masu[g].part).fold((0.0, 0.0), |o, (l, j)| {
            let k = (-0.5 * (l / nagasa).powi(2)).exp();
            (o.0 + k * moto[j], o.1 + k)
        });
        s < 0.55 * a
    };
    let hosoi: Vec<f32> = (0..gw * gh).into_par_iter().map(|g| (dekiru(g) && masu[g].flat && moto[g] > 0.6 && hiroku(g) < 0.55 && kage_no_aida(g)) as u8 as f32).collect();
    let mut hosoi: Vec<f32> = blur_in(&blur_in(&hosoi)).iter().enumerate().map(|(g, &a)| (dekiru(g) && a > 0.5) as u8 as f32).collect();
    drop_specks(&mut hosoi, gw, &vec![0.0; gw * gh], least);
    let akarui: Vec<bool> = b.iter().zip(&hosoi).map(|(&b, &h)| b < 0.5 || h > 0.5).collect();
    // q から刀の流れをたどる。ok は、そこへ進んでよいか
    let nagare = |q: (f32, f32), sign: f32, long: f32, ok: &dyn Fn((f32, f32), usize) -> bool| {
        let g = cell_at(q.0, q.1).unwrap_or(0);
        let (mut p, mut d, mut a) = (q, (masu[g].d.0 * sign, masu[g].d.1 * sign), vec![]);
        while a.len() as f32 * st < long {
            let Some(m) = cell_at(p.0, p.1) else { break };
            let e = masu[m].d;
            let k = if e.0 * d.0 + e.1 * d.1 < 0.0 { -1.0 } else { 1.0 };
            let e = (e.0 * k, e.1 * k);
            if e.0 * d.0 + e.1 * d.1 < 0.8 {
                break;
            }
            let r = (p.0 + e.0 * st, p.1 + e.1 * st);
            let Some(n) = cell_at(r.0, r.1) else { break };
            if masu[n].part != masu[g].part || !ok(r, n) {
                break;
            }
            a.push(r);
            (p, d) = (r, e);
        }
        a
    };
    // 面の端まで通る列を 1 本決めたら、その両隣へ、同じ間をあけて次の列を送る。列は、あとで長短の彫り跡に刻む。
    // 短い彫り跡を 1 本ずつ置くと、間のずれた束どうしがぶつかって、継ぎ目に黒い塊が並ぶ
    struct Tsugi {
        q: (f32, f32),
        i: i32,
        j: i32,
        /// 送り元の列の区切り。物の境を越えては送らない。越えると、動く波の列が、動かない岩の彫り方まで決めてしまう
        part: Option<u32>,
    }
    // 列の長さの上限。流れが輪になっていると、終わりがない
    let hashi = (w + h) as f32;
    // 列の中の場所は、列の端ではなく、始めた点（moto 番目）から数える。端から数えると、物の見えている端が少し動いただけで、
    // 隣の列も切れ目も全部ずれて、アニメでは、動いていない所まで彫り直しになる
    let okuru = |o: &Tsugi, line: &[(f32, f32)], moto: usize, gap: f32| -> Vec<Tsugi> {
        let every = ((8.0 * unit * ppm / st) as i32).max(4);
        let (moto, n) = (moto as i32, line.len() as i32);
        // 始めた点に近いほうから
        let far = moto.max(n - moto) / every + 1;
        let mut ks: Vec<(i32, i32)> = (0..=far).flat_map(|m| [m, -m - 1]).map(|m| (m, moto + m * every + (hash(o.i, o.j, 1000 + ban(m)) * every as f32) as i32)).filter(|k| (0..n).contains(&k.1)).collect();
        if ks.is_empty() {
            ks.push((0, moto));
        }
        ks.into_iter()
            .flat_map(|(m, k)| [(m, k, -1.0f32), (m, k, 1.0)])
            .map(|(m, k, e)| {
                let (k, n) = (k as usize, ban(m) * 2 + (e > 0.0) as u32);
                let (a, b) = (line[k.max(1) - 1], line[(k + 1).min(line.len() - 1)]);
                let l = (b.0 - a.0).hypot(b.1 - a.1).max(1e-6);
                let e = e * gap * lerp(1.01, 1.08, hash(o.i, o.j, 2000 + n)) / l;
                let (i, j) = ((hash(o.i, o.j, 3000 + n) * 1e6) as i32, (hash(o.i, o.j, 4000 + n) * 1e6) as i32);
                Tsugi { q: (line[k].0 - (b.1 - a.1) * e, line[k].1 + (b.0 - a.0) * e), i, j, part: o.part }
            })
            .collect()
    };
    // 列を、長短の彫り跡に刻む。long は 0〜1 から長さ（画素）を決める。端が短く余ったら、隣につなげる。答えは、彫り跡の番号と範囲
    let kizamu = |line: &[(f32, f32)], moto: usize, i: i32, j: i32, kasane: usize, long: &dyn Fn(f32) -> f32| -> Vec<(u32, std::ops::Range<usize>)> {
        let nagasa = |k: i32| ((long(hash(i, j, 5000 + ban(k))) / st) as i32).max(3);
        let (n, least) = (line.len() as i32, (long(0.0) * 0.6 / st) as i32);
        // 始めた点は、1 本目の途中に置いて、隣の列と切れ目が並ばないようにする
        let (mut k, mut a) = (0, moto as i32 - (nagasa(0) as f32 * hash(i, j, 5999)) as i32);
        while a > 0 {
            k -= 1;
            a -= nagasa(k);
        }
        let mut o: Vec<(i32, i32, i32)> = vec![];
        while a < n {
            let b = a + nagasa(k);
            // 端で短く切れるものは、隣とつなげる
            match o.last_mut() {
                Some(e) if n - a <= least || e.2 <= least => (e.0, e.2) = (if e.2 <= least { k } else { e.0 }, b.min(n)),
                _ => {
                    if b > 0 {
                        o.push((k, a.max(0), b.min(n)));
                    }
                }
            }
            (a, k) = (b, k + 1);
        }
        o.into_iter()
            .map(|(k, a, b)| {
                // 抜きは細く長いので、次の彫り跡を重ねる。どこも同じ重なりでは、切れ目が黒い粒になって一面に散るので、
                // ほとんどは深く重ねて 1 本の長い線に見せ、7 本に 1 本だけ切れ目を見せる
                // 暗い所では、切れ目が大きな黒い粒になるので、見せない
                let kurai = line.get(b as usize).and_then(|p| cell_at(p.0, p.1)).map_or(1.0, |g| tone[g]);
                let kasane = if hash(i, j, 5500 + ban(k)) < 0.14 * smooth(0.5, 0.7, kurai) { kasane } else { kasane * 3 };
                (ban(k), a as usize..((b + (b - a) * kasane as i32 / 100).min(n)) as usize)
            })
            .collect()
    };
    // 彫り始めの点は、同じ彫り方をする所の、縁から離れた内側を先にする。縁のそばから始めると、
    // 前を横切る物や波で縁が少し動いただけで、最初の 1 本が入れ替わり、面の全部が彫り直しになる
    let uchi = |ok: &dyn Fn(usize) -> bool| -> Vec<&(f32, i32, i32)> {
        let far = HERI * ppm / step as f32;
        let mut a: Vec<f32> = (0..gw * gh).map(|g| if ok(g) { far } else { 0.0 }).collect();
        let onaji = |a: &[f32], g: usize, j: usize| if masu[g].part == masu[j].part { a[j] } else { 0.0 };
        for g in 0..gw * gh {
            let (x, y) = (g % gw, g / gw);
            let e = (if x > 0 { onaji(&a, g, g - 1) } else { far }).min(if y > 0 { onaji(&a, g, g - gw) } else { far });
            a[g] = a[g].min(e + 1.0);
        }
        for g in (0..gw * gh).rev() {
            let (x, y) = (g % gw, g / gw);
            let e = (if x + 1 < gw { onaji(&a, g, g + 1) } else { far }).min(if y + 1 < gh { onaji(&a, g, g + gw) } else { far });
            a[g] = a[g].min(e + 1.0);
        }
        let (naka, heri): (Vec<_>, Vec<_>) = seeds.iter().partition(|&&(_, i, j)| cell_at((i as f32 + 0.5) * s * ppm, (j as f32 + 0.5) * s * ppm).is_some_and(|g| a[g] >= far));
        naka.into_iter().chain(heri).collect()
    };
    let mut matsu = std::collections::VecDeque::new();
    // 1 本彫って、物の境の内側だけを板に写す
    let mut utsusu = |white: &mut [f32], line: &[(f32, f32)], wd: &[f32], part: u32| {
        engrave(&mut one, w, h, line, wd);
        let m = wd.iter().copied().fold(0.0, f32::max) * 0.5 + 2.0;
        let (lo, hi) = line.iter().fold(((f32::MAX, f32::MAX), (0.0f32, 0.0f32)), |(a, b), p| ((a.0.min(p.0), a.1.min(p.1)), (b.0.max(p.0), b.1.max(p.1))));
        for y in (lo.1 - m).max(0.0) as usize..((hi.1 + m).max(0.0) as usize + 1).min(h) {
            for x in (lo.0 - m).max(0.0) as usize..((hi.0 + m).max(0.0) as usize + 1).min(w) {
                let i = y * w + x;
                if one[i] > 0.0 {
                    if bound[i] == part {
                        white[i] = white[i].max(one[i]);
                    }
                    one[i] = 0.0;
                }
            }
        }
    };
    for &(_, i, j) in uchi(&|g| tone[g] >= DARK && !akarui[g] && !blank(masu[g].part)) {
        let q = ((i as f32 + hash(i, j, 62)) * s * ppm, (j as f32 + hash(i, j, 63)) * s * ppm);
        matsu.push_back(Tsugi { q, i, j, part: None });
        while let Some(o) = matsu.pop_front() {
            let Tsugi { q, i, j, .. } = o;
            let Some(g) = cell_at(q.0, q.1) else { continue };
            let (t, part) = (tone[g], masu[g].part);
            if o.part.is_some_and(|p| p != part) {
                continue;
            }
            let o = Tsugi { part: Some(part), ..o };
            if t < DARK || akarui[g] || blank(part) || !clear(&drawn, q.0, q.1, part, gap(t, g)) {
                continue;
            }
            let no_ = masu[g].katana;
            let long = KATANA[no_].long * size[g] / KATANA[no_].gap;
            // 紙と細かい葉は 1 本ずつ、ほかの面は、端まで通る列にする
            let hitotsu = matches!(no_, 3 | HA | ISHI | HARI) || part < SORA && fine(part);
            let nagasa = |r: f32| if no_ == HA { lerp(2.6, 5.0, r) } else if no_ == HARI { lerp(3.0, 7.0, r) } else if no_ == ISHI { lerp(0.9, 1.7, r) } else if no_ == 3 { lerp(6.0, 24.0, r) } else { lerp(10.0, 46.0, r) * lerp(1.7, 1.0, smooth(0.2, 0.7, t)) } * unit * long * lerp(0.6, 1.0, t) * ppm;
            let long = if hitotsu { nagasa(hash(i, j, 64)) } else { hashi };
            let run = |sign: f32, long: f32| nagare(q, sign, long, &|r, n| tone[n] >= DARK * 0.8 && clear(&drawn, r.0, r.1, part, gap(tone[n], n) * if hitotsu { 0.72 } else { lerp(0.45, 0.72, smooth(0.55, 0.8, tone[n])) }));
            let k = lerp(0.3, 0.7, hash(i, j, 65));
            let mut line: Vec<(f32, f32)> = run(-1.0, long * k).into_iter().rev().collect();
            let moto = line.len();
            line.push(q);
            line.extend(run(1.0, long * (1.0 - k)));
            let n = line.len();
            // 点のような彫りは散らかって見えるので、細かい葉の外では彫らない
            if n < 3 || (n as f32) * st < if part < SORA && fine(part) { 0.9 } else if no_ == ISHI { 0.6 } else if matches!(no_, HA | HARI) { 1.6 } else { lerp(if no_ == 3 { 2.2 } else { 5.0 }, 2.2, smooth(0.15, 0.5, t)) * size[g] } * unit.min(1.0) * ppm {
                continue;
            }
            // 紙では、白くさらう所からわずかにはみ出す彫り跡は彫らない。四角い端が並んで、境がこぶのように見える
            if no_ == 3 {
                let soto = line.iter().filter(|p| cell_at(p.0, p.1).is_some_and(|g| !akarui[g])).count();
                if soto < n && soto as f32 * st < 3.0 * gap(t, g) {
                    continue;
                }
            }
            // 隣の列と寄った所は、間に合わせて細く彫る。同じ太さで寄せると、間の山がなくなって、灰色につぶれる
            let semai: Vec<f32> = line
                .iter()
                .map(|p| {
                    let g = cell_at(p.0, p.1).map_or(1.0, |g| gap(tone[g], g));
                    if hitotsu { 1.0 } else { tonari(&drawn, p.0, p.1, part, g) / g }
                })
                .collect();
            for p in &line {
                drawn[(p.1 / cell) as usize * cw + (p.0 / cell) as usize].push((p.0, p.1, part));
            }
            if !hitotsu {
                matsu.extend(okuru(&o, &line, moto, gap(t, g)));
            }
            for (at, kire) in if hitotsu { vec![(0, 0..n)] } else { kizamu(&line, moto, i, j, 16, &nagasa) } {
                let (line, semai) = (&line[kire.clone()], &semai[kire]);
                let n = line.len();
                if n < 3 {
                    continue;
                }
                let id = (hash(i, j, 6000 + at) * 1e6) as i32;
                let flip = hash(i, j, 7000 + at) < 0.12;
                // 対比で明るくした所で終わる彫り跡は、端を細く抜かずに、手前の物の縁まで太いまま彫る。抜くと、黒い物の縁が暗くなって、形が後ろに溶ける
                let futoi = |p: (f32, f32)| cell_at(p.0, p.1).map_or(0.0, |g| 0.9 * smooth(0.02, 0.12, ageta[g]));
                let hashikko = [futoi(line[0]), futoi(line[n - 1])];
                // 明るいほど深く、太い。短い彫り跡は、丸い玉に見えないように細くする
                let most = if no_ == 3 { f32::MAX } else if no_ == ISHI { 0.8 * n as f32 * st } else if no_ == HA { 0.42 * n as f32 * st } else { 0.36 * n as f32 * st };
                let wd: Vec<f32> = (0..n)
                    .map(|k| {
                        let u = k as f32 / (n - 1) as f32;
                        let u = if flip { 1.0 - u } else { u };
                        let Some(g) = cell_at(line[k].0, line[k].1) else { return 0.0 };
                        let (t, (a, b)) = (tone[g], KATANA[no_].wide);
                        (gap(t, g) * lerp(a, b, t.powf(1.3)) * lerp(1.0, if no_ == 3 { 1.7 } else { 1.35 }, smooth(0.86, 1.0, t))).min(most) * semai[k] * lerp(Katana::shape(no_, u), 1.0, if k * 2 < n { hashikko[0] } else { hashikko[1] }) * (0.86 + 0.28 * noise(u * 5.0, id as f32, 66))
                    })
                    .collect();
                // 手のゆれ
                let line: Vec<_> = line
                    .iter()
                    .enumerate()
                    .map(|(k, p)| {
                        let u = k as f32 * st / ppm;
                        (p.0 + (noise(u * 0.3, id as f32, 67) - 0.5) * 0.3 * ppm, p.1 + (noise(u * 0.3, id as f32, 68) - 0.5) * 0.3 * ppm)
                    })
                    .collect();
                utsusu(&mut white, &line, &wd, part);
            }
        }
    }
    // 彫り跡の端どうしのすきまは、黒い粒に見える。広く残った所に、細い刀を 1 本ずつ入れる
    for &(no, i, j) in &seeds {
        let q = ((i as f32 + hash(i, j, 262)) * s * ppm, (j as f32 + hash(i, j, 263)) * s * ppm);
        let Some(g) = cell_at(q.0, q.1) else { continue };
        let (t, part) = (tone[g], masu[g].part);
        if t < UMERU || akarui[g] || blank(part) || matches!(masu[g].katana, 3 | HA | ISHI | HARI) || part < SORA && fine(part) {
            continue;
        }
        // まわりの、半径 r の中に、彫った所がないか
        let kuroi = |p: (f32, f32), r: f32| {
            (0..17).all(|k| {
                let (a, l) = (k as f32 * std::f32::consts::TAU / 8.0, r * [0.0, 0.5, 1.0][(k as usize + 7) / 8]);
                let (x, y) = (p.0 + a.cos() * l, p.1 + a.sin() * l);
                x < 0.0 || y < 0.0 || x >= w as f32 || y >= h as f32 || white[y as usize * w + x as usize] < 0.4
            })
        };
        // 暗い所の彫り跡は細く、間が広いので、そのぶん広く空いた所だけを埋める
        let r = gap(t, g) * lerp(0.62, 0.42, smooth(0.1, 0.25, t));
        if !kuroi(q, r) {
            continue;
        }
        let run = |sign: f32| nagare(q, sign, gap(t, g) * 3.0, &|p, n| tone[n] >= UMERU * 0.8 && kuroi(p, r * 0.7));
        let mut line: Vec<(f32, f32)> = run(-1.0).into_iter().rev().collect();
        line.push(q);
        line.extend(run(1.0));
        let n = line.len();
        if n < 3 || n as f32 * st < gap(t, g) * 1.7 {
            continue;
        }
        let k = (gap(t, g) * lerp(0.16, 0.9, t.powf(1.3))).min(0.3 * n as f32 * st);
        let wd: Vec<f32> = (0..n).map(|i| k * Katana::shape(2, i as f32 / (n - 1) as f32) * (0.86 + 0.28 * no)).collect();
        utsusu(&mut white, &line, &wd, part);
    }

    // 手前の物の縁を暗くする前の明るさ
    let hikari: Vec<f32> = (0..4).fold(moto.clone(), |a, _| blur_in(&a)).iter().zip(&shizumi).map(|(t, k)| t * k).collect();
    // ほとんどが真っ白にさらわれる、壁のように立った面。屋根のような斜めの面では、残した線が傾きを見せるので、数えない
    let masshiro: std::collections::HashSet<u32> = parts.iter().filter(|(_, a)| a.iter().map(|&g| masu[g].katamuki).sum::<f32>() > 0.8 * a.len() as f32 && rank(a.iter().map(|&g| hikari[g]).collect(), 0.3) >= 0.97).map(|(&p, _)| p).collect();
    // さらった所に残す、細い山
    let mut yama = vec![0.0f32; w * h];
    let sukima = |t: f32, g: usize| set.haba * ppm * size[g] * lerp(0.95, 2.3, ((t - SARAU) / (1.0 - SARAU)).clamp(0.0, 1.0));
    // これより明るければ、山を残さず真っ白にさらう。灯りを透かす紙は、線が多いとガラスに見えるので、早めに白くする。灯りそのものには残さない
    let shiroi = |g: usize| if masu[g].katana != 3 { 0.97 } else if masu[g].glow > 0.0 { 0.0 } else { 0.84 };
    let mut drawn: Vec<Vec<(f32, f32, u32)>> = vec![vec![]; cw * ch];
    for &(_, i, j) in uchi(&|g| akarui[g] && tone[g] <= shiroi(g)) {
        let q = ((i as f32 + hash(i, j, 162)) * s * ppm, (j as f32 + hash(i, j, 163)) * s * ppm);
        matsu.push_back(Tsugi { q, i, j, part: None });
        while let Some(o) = matsu.pop_front() {
            let Tsugi { q, i, j, .. } = o;
            let Some(g) = cell_at(q.0, q.1) else { continue };
            let (t, part) = (tone[g], masu[g].part);
            if o.part.is_some_and(|p| p != part) {
                continue;
            }
            let o = Tsugi { part: Some(part), ..o };
            if !akarui[g] || t > shiroi(g) || !clear(&drawn, q.0, q.1, part, sukima(t, g)) {
                continue;
            }
            // 石の明るい所には、短い跡だけを散らす
            let ishi = masu[g].katana == ISHI;
            let nagasa = |r: f32| if ishi { lerp(0.9, 2.2, r) } else { lerp(8.0, 32.0, r) } * unit * size[g] * ppm;
            let hashi = if ishi { nagasa(hash(i, j, 164)) * 0.5 } else { hashi };
            // 白くさらった所へは、長短を付けて抜く。境でそろって止めると、角の細い影が縫い目のように見える
            let nokori = std::cell::Cell::new(0.0);
            // さらった所の外へは、少しだけ、長短を付けてはみ出す
            let soto = std::cell::Cell::new(0.0);
            let nobasu = |n: u32| {
                soto.set(hash(i, j, 168 + n) * HAMI * unit * size[g] * ppm / st);
                nokori.set(hash(i, j, 166 + n) * if masu[g].katana == 3 { NUKI * 0.3 } else { NUKI } * unit * size[g] * ppm / st);
            };
            let ok = |r: (f32, f32), n: usize| {
                if tone[n] >= shiroi(n) {
                    nokori.set(nokori.get() - 1.0);
                }
                if !akarui[n] {
                    soto.set(soto.get() - 1.0);
                }
                (nada[n] > SARAU - 0.05 || shima[n]) && soto.get() >= 0.0 && nokori.get() >= 0.0 && clear(&drawn, r.0, r.1, part, sukima(tone[n], n) * 0.6)
            };
            nobasu(0);
            let mut line: Vec<(f32, f32)> = nagare(q, -1.0, hashi, &ok).into_iter().rev().collect();
            let moto = line.len();
            line.push(q);
            nobasu(1);
            line.extend(nagare(q, 1.0, hashi, &ok));
            let n = line.len();
            if (n as f32) * st < if ishi { 0.6 } else { 2.6 } * unit.min(1.0) * size[g] * ppm {
                continue;
            }
            // 手前の物を立てるために付けた、縁の細い暗がりだけから、白くさらった所へ伸びる線は、毛が生えたように見えるので、残さない。
            // 光でできた陰から伸びる線は、彫りの味なので残す
            let naka: Vec<usize> = line.iter().filter_map(|p| cell_at(p.0, p.1)).filter(|&g| tone[g] < shiroi(g)).collect();
            let kurasa = naka.iter().map(|&g| (hikari[g] - tone[g]).max(0.0)).sum::<f32>();
            // もともと少し暗いだけの広い面の線まで消さないように、縁のために暗くした分も見る
            let ke = kurasa > KE * naka.len() as f32 && naka.iter().filter(|&&g| hikari[g] >= shiroi(g) - 0.02).count() * 10 > naka.len() * 7;
            // 丸い物の肌には、筋を残さない
            let ke = ke || marui.contains_key(&part);
            // ほとんど真っ白な面では、わずかに暗いだけの所の線も、ぽつんと浮いて毛に見える
            let ke = ke || masshiro.contains(&part) && naka.iter().map(|&g| hikari[g]).sum::<f32>() > 0.92 * naka.len() as f32;
            if !ishi && part < KASUMI && masu[g].katana != 3 && ke {
                continue;
            }
            for p in &line {
                drawn[(p.1 / cell) as usize * cw + (p.0 / cell) as usize].push((p.0, p.1, part));
            }
            if !ishi {
                matsu.extend(okuru(&o, &line, moto, sukima(t, g)));
            }
            for (at, kire) in kizamu(&line, moto, i, j, 0, &nagasa) {
                let line = &line[kire];
                let n = line.len();
                if n < 3 {
                    continue;
                }
                let id = (hash(i, j, 6000 + at) * 1e6) as i32;
                let akarusa: Vec<f32> = line.iter().map(|p| ((cell_at(p.0, p.1).map_or(1.0, |g| tone[g]) - SARAU) / (1.0 - SARAU)).clamp(0.0, 1.0)).collect();
                let nara = (2.5 * unit * size[g] * ppm / st) as usize;
                let wd: Vec<f32> = (0..n)
                    .map(|k| {
                        let u = k as f32 / (n - 1) as f32;
                        // 明るさは、線に沿ってならす。細い影を横切る所だけが太いと、数珠のように見える
                        let e = akarusa[k.saturating_sub(nara)..(k + nara + 1).min(n)].iter().sum::<f32>() / ((k + nara + 1).min(n) - k.saturating_sub(nara)) as f32;
                        (set.haba * ppm * size[g] * lerp(0.80, 0.22, e.powf(0.55))).min(0.14 * n as f32 * st) * (4.0 * u * (1.0 - u)).powf(0.6) * (0.7 + 0.6 * noise(u * 6.0, id as f32, 166))
                    })
                    .collect();
                engrave(&mut yama, w, h, line, &wd);
            }
        }
    }
    let hiroi: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let yure = if masu[(i / w / step) * gw + i % w / step].katana == 3 { 0.3 } else { 0.8 };
            let at = |s: u32| (noise(x / ppm * 0.5, y / ppm * 0.5, s) - 0.5) * yure * ppm;
            let of = |x: f32, y: f32| cell_at(x, y).filter(|&g| masu[g].part == bound[i]);
            of(x + at(97), y + at(98)).or_else(|| of(x, y)).is_some_and(|g| akarui[g]) as u8 as f32
        })
        .collect();
    let hiroi = blur(&hiroi, w, h, 0.17 * ppm);
    white.par_iter_mut().enumerate().for_each(|(i, o)| *o = o.max(smooth(0.36, 0.64, hiroi[i])) * (1.0 - yama[i]));

    // 物の境: 明るい所には細い山を残し、暗い所では細く彫って形を見せる
    let at = |i: usize| (i / w / step) * gw + i % w / step;
    let far = |i: usize, dx: i32, dy: i32| {
        let o = (0.8 * ppm) as i32;
        let (x, y) = (((i % w) as i32 + dx * o).clamp(0, w as i32 - 1), ((i / w) as i32 + dy * o).clamp(0, h as i32 - 1));
        tone[at(y as usize * w + x as usize)]
    };
    let has = |i: usize| men(i).is_none_or(|m| zai[m.mat as usize].line);
    // 首と髪のように、明るい色の物と黒い物が、陰の中で 1 つの黒につながる所は、境を細く彫る。答えは、黒いほうの物
    let kuroi = |i: usize| men(i).map(|m| zai[m.mat as usize].rgb).map(|c| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]);
    // 首のしわのような小さな物は、切れ端だけが彫られて、ごみに見えるので数えない。見えているひと続きの広さ（mm²）で決める
    let mieru: Vec<bool> = {
        let (mut o, mut mita, mut a) = (vec![false; w * h], vec![false; w * h], vec![]);
        for s in 0..w * h {
            if std::mem::replace(&mut mita[s], true) {
                continue;
            }
            a.clear();
            a.push(s);
            let mut k = 0;
            while k < a.len() {
                let (i, x, y) = (a[k], a[k] % w, a[k] / w);
                for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                    if ok && !mita[j] && key[j] == key[s] {
                        mita[j] = true;
                        a.push(j);
                    }
                }
                k += 1;
            }
            if a.len() as f32 > CHIISAI * ppm * ppm {
                a.iter().for_each(|&i| o[i] = true);
            }
        }
        o
    };
    let iro_sakai = |i: usize, j: usize| {
        let front = key[if v.inv[i] >= v.inv[j] { i } else { j }];
        let (a, b) = kuroi(i).zip(kuroi(j))?;
        (key[i] != key[j] && front < KASUMI && !fine(front) && [i, j].iter().all(|&i| mieru[i]) && a.max(b) > 0.45 && a.min(b) < 0.08).then(|| key[if a < b { i } else { j }])
    };
    // 髪の筋のような細かい物が境を横切る所でも、線を切らない。切れると、ミシン目のような点線になる
    let sakai_chikai = |i: usize, j: usize| {
        let me = match (fine(key[i]), fine(key[j])) {
            (true, false) => j,
            (false, true) => i,
            _ => return false,
        };
        let (r, x, y) = ((0.7 * ppm) as i32, (i % w) as i32, (i / w) as i32);
        kuroi(me).is_some_and(|c| c < 0.08)
            && (-r..=r).flat_map(|b| (-r..=r).map(move |a| (x + a, y + b))).any(|(p, q)| {
                let k = (q * w as i32 + p) as usize;
                p >= 0 && q >= 0 && p + 1 < w as i32 && q + 1 < h as i32 && [k + 1, k + w].iter().any(|&l| iro_sakai(k, l) == Some(key[me]))
            })
    };
    // あごと首のように、1 つの物の中で面が谷に折れる所。明るい色の物が陰で黒くなると、形が消えるので、谷の底を細く彫る。
    // 障子のような透ける紙は、桟のわきに出るので除く。答えは、谷の両側の面が折れる角度。
    // 奥行きの差で見ると、浅い角度で見た傘の、わずかな折り目まで拾う。谷に沿って描いた線や髪の筋のような小さな物は、またいで、向こうの同じ面と比べる
    let o = ((0.3 * ppm) as usize).max(1);
    let fukasa = |i: usize, d: usize| {
        // 両側へ何点か見て、いちばんゆるい傾きをとる。細い筋が盛り上がっているだけなら、その向こうに平らな面がある
        let katamuki = |f: &dyn Fn(usize) -> Option<usize>| {
            let mut a: Option<f32> = None;
            let mut toi = 0;
            for m in 1..=6 {
                let Some(j) = f(m * d).filter(|&j| j < w * h && key[j] < KASUMI && (key[j] == key[i] || !mieru[j])) else { break };
                if key[j] == key[i] {
                    let k = (v.dist(i) - v.dist(j)) / m as f32;
                    (a, toi) = (Some(a.map_or(k, |a| a.min(k))), m);
                }
            }
            // 物の境の画素は、隣の物の高さを引きずっているので、同じ面が続いている所だけを見る
            a.filter(|_| toi >= 3)
        };
        let mm = v.cam.fx / o as f32 / if v.cam.persp { v.dist(i).max(1e-6) } else { 1.0 };
        katamuki(&|n| i.checked_sub(n)).zip(katamuki(&|n| Some(i + n))).map(|(a, b)| (a * mm, b * mm)).map_or(0.0, |(a, b)| a.atan() + b.atan())
    };
    let tani = |i: usize| {
        let (x, y) = (i % w, i / w);
        if key[i] >= KASUMI || !mieru[i] || fine(key[i]) || bar[i] || x < o + 1 || y < o + 1 || x + o + 1 >= w || y + o + 1 >= h || tone[at(i)] > 0.1 || men(i).is_some_and(|m| zai[m.mat as usize].thin) || kuroi(i).is_none_or(|c| c < 0.45) || !has(i) {
            return 0.0;
        }
        // 片側が白くさらわれていれば、境はもう見えている
        if marui.contains_key(&key[i]) && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(x, y)| far(i, x, y) > 0.5) {
            return 0.0;
        }
        let (a, b) = (fukasa(i, o), fukasa(i, o * w));
        let (k, d, e) = if a > b { (a, o, 1) } else { (b, o * w, w) };
        // 底だけを残す
        if k >= fukasa(i - e, d) && k > fukasa(i + e, d) { smooth(TANI.0, TANI.1, k) } else { 0.0 }
    };
    let edge: Vec<(f32, f32)> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let mut o = (0.0f32, 1.7 * smooth(0.0, 0.4, set.taihi) * tani(i) * lerp(0.3, 1.2, smooth(0.12, 0.65, noise((i % w) as f32 / ppm * 0.16, (i / w) as f32 / ppm * 0.16, 77))));
            for (ok, j, dx, dy) in [(i % w + 1 < w, i + 1, 1, 0), (i / w + 1 < h, i + w, 0, 1)] {
                if !ok || key[i] == key[j] || bar[i] || bar[j] || !has(if v.inv[i] >= v.inv[j] { i } else { j }) {
                    continue;
                }
                let m = far(i, -dx, -dy).max(far(j, dx, dy));
                if m > 0.25 {
                    // 明るい空の日の縁は、ひと続きの円を刀で彫るので、太さがそろわない。そろうと、そこだけ機械で引いた線に見える
                    let (a, b) = (&masu[at(i)], &masu[at(j)]);
                    let hi = set.sky != 3 && (a.part == SORA && b.glow > 0.0 || b.part == SORA && a.glow > 0.0);
                    o.0 = if hi { lerp(0.75, 2.6, smooth(0.25, 0.75, noise((i % w) as f32 / ppm * 0.11, (i / w) as f32 / ppm * 0.11, 78))) } else { 1.0 };
                } else {
                    // 光のまったく届かない所でも、前後の離れた物の形は、細い線で示す
                    let (a, b) = (v.inv[i].min(v.inv[j]), v.inv[i].max(v.inv[j]));
                    let front = key[if v.inv[i] >= v.inv[j] { i } else { j }];
                    // 髪と傘のように、前後が近い物どうしは、光の来る側の縁だけを彫る
                    let hanare = if v.cam.persp { b / a.max(1e-9) } else { 1.0 };
                    let shape = if hanare > CHIKAI && front < KASUMI && !fine(front) {
                        // 光の来る側の縁は太く、反対の側は細くかすれさせる。同じ太さでは、図面の線に見える
                        let (e, s) = (at(if v.inv[i] >= v.inv[j] { i } else { j }), if v.inv[i] >= v.inv[j] { 1.0 } else { -1.0 });
                        let c = (dx as f32 * masu[e].l.0 + dy as f32 * masu[e].l.1) * s;
                        smooth(0.0, 0.4, set.taihi) * lerp(0.62, 2.6, smooth(-0.35, 0.9, c)) * if hanare > 1.25 { 1.0 } else { smooth(0.0, 0.5, c) }
                    } else {
                        0.0
                    };
                    let wakeru = iro_sakai(i, j).is_some() || sakai_chikai(i, j);
                    let shape = if wakeru { shape.max(1.7 * smooth(0.0, 0.4, set.taihi)) } else { shape };
                    o.1 = smooth(0.0, 0.10, m).max(shape) * lerp(0.3, 1.2, smooth(0.12, 0.65, noise((i % w) as f32 / ppm * 0.16, (i / w) as f32 / ppm * 0.16, 77)));
                }
            }
            o
        })
        .collect();
    let wide = |a: Vec<f32>, r: f32| -> Vec<f32> {
        let r = r * ppm * 0.6;
        blur(&a, w, h, r).iter().map(|&b| smooth(0.16, 0.30, b * r)).collect()
    };
    let keep = wide(edge.iter().map(|e| e.0).collect(), 0.26);
    let line = wide(edge.iter().map(|e| e.1).collect(), 0.22);

    // 細い物は、後ろが明るければ黒い線、暗ければ白い線にする
    let thin_on = bar.iter().any(|&b| b);
    let (mut black, mut pale) = (vec![0.0f32; w * h], vec![0.0f32; w * h]);
    if thin_on || !strokes.is_empty() {
        let is_bar: Vec<f32> = (0..gw * gh).map(|g| bar[mid(g)] as u8 as f32).collect();
        let sg = (1.2 * ppm / step as f32).max(0.5);
        let mean = |k: &dyn Fn(usize) -> f32| -> Vec<f32> {
            let a: Vec<f32> = (0..gw * gh).map(k).collect();
            let b: Vec<f32> = (0..gw * gh).map(|g| a[g] * tone[g]).collect();
            blur(&b, gw, gh, sg).iter().zip(&blur(&a, gw, gh, sg)).map(|(b, a)| if *a > 1e-4 { b / a } else { 0.0 }).collect()
        };
        let back = mean(&|g| 1.0 - is_bar[g]);
        if thin_on {
            let own = mean(&|g| is_bar[g]);
            // 角を刃の分だけ丸める
            let m = blur(&bar.iter().map(|&b| b as u8 as f32).collect::<Vec<_>>(), w, h, (0.10 * ppm).max(0.5));
            // 自分も後ろも真っ黒な細い物は、傘の骨のように、形だけを細い白い線で見せる。障子の桟のように、明るい所にもかかる素材は、
            // 黒い線と白い線が混ざるので、黒いままにする
            let mut ura: std::collections::HashMap<u32, (f32, f32)> = Default::default();
            for g in (0..gw * gh).filter(|&g| bar[mid(g)]) {
                if let Some(m) = men(mid(g)) {
                    let e = ura.entry(m.mat).or_default();
                    *e = (e.0 + back[g], e.1 + 1.0);
                }
            }
            // 骨の集まる所では、線どうしがくっついて白い塊になるので、間を空ける
            let komi = blur(&bar.iter().map(|&b| b as u8 as f32).collect::<Vec<_>>(), w, h, 0.7 * ppm);
            black.par_iter_mut().zip(pale.par_iter_mut()).enumerate().filter(|(i, _)| m[*i] > 0.0).for_each(|(i, (b, p))| {
                let g = at(i);
                *b = smooth(0.30, 0.60, m[i]);
                let kurai = own[g] <= 0.04;
                if back[g] < 0.4 && !(kurai && men(i).and_then(|m| ura.get(&m.mat)).is_none_or(|u| u.0 > 0.06 * u.1)) {
                    let k = if kurai { lerp(0.72, 1.3, smooth(0.75, 0.92, komi[i])) } else { lerp(0.72, 0.36, smooth(0.0, 0.6, own[g])) };
                    *p = smooth(k - 0.12, k + 0.12, m[i]);
                }
            });
        }
        for (i, s) in strokes.iter().enumerate() {
            for run in visible(s, v) {
                let n = run.len();
                let wd = |on: bool| -> Vec<f32> {
                    (0..n)
                        .map(|k| {
                            let t = k as f32 / (n - 1) as f32;
                            let b = cell_at(run[k].0, run[k].1).map_or(0.0, |g| back[g]);
                            let e = if on { smooth(0.34, 0.46, b) } else { smooth(0.46, 0.34, b) };
                            e * s.w * ppm * (0.35 + 0.65 * (4.0 * t * (1.0 - t)).powf(0.45)) * (0.88 + 0.24 * noise(t * 5.0, i as f32, 2))
                        })
                        .collect()
                };
                engrave(&mut black, w, h, &run, &wd(true));
                engrave(&mut pale, w, h, &run, &wd(false));
            }
        }
    }
    // 顔の上の目鼻は、境をゆらすと、白目や鼻先のような細い所がつぶれる。まわりがみな明るい肌の所だけは、元の形のとおりに彫る
    let kao = (!marui.is_empty()).then(|| {
        let of = |f: &(dyn Fn(usize) -> bool + Sync), r: f32| blur(&(0..w * h).into_par_iter().map(|i| f(i) as u8 as f32).collect::<Vec<_>>(), w, h, (r * ppm).max(0.5));
        let komakai = |i: usize| key[i] < KASUMI && fine(key[i]);
        let sen = |i: usize| komakai(i) && kuroi(i).is_none_or(|c| c < 0.45);
        // 明るい肌の上で、目鼻の線に触れている暗い升目は、線の続きで、陰ではない
        let soba = |g: usize| {
            let chikai = |f: &dyn Fn(usize) -> bool| (-2..=2i32).any(|y| (-2..=2i32).any(|x| {
                let (p, q) = ((g % gw) as i32 + x, (g / gw) as i32 + y);
                p >= 0 && q >= 0 && p < gw as i32 && q < gh as i32 && f(q as usize * gw + p as usize)
            }));
            chikai(&|g| fine(masu[g].part)) && chikai(&|g| marui.contains_key(&masu[g].part) && tone[g] > 0.5)
        };
        // 黒い形、そのそば、髪や着物や陰のそば、明るい肌のそば
        (of(&sen, 0.08), of(&sen, 0.35), of(&|i| !komakai(i) && !(marui.contains_key(&key[i]) && (tone[at(i)] > 0.5 || soba(at(i)))), 0.35), of(&|i| marui.contains_key(&key[i]) && tone[at(i)] > 0.5, 0.35))
    });
    // 何も彫らずに、すっかりさらう所
    let bare = key.iter().any(|&k| blank(k)).then(|| blur(&key.iter().map(|&k| blank(k) as u8 as f32).collect::<Vec<_>>(), w, h, 0.17 * ppm));
    let mut c: Vec<f32> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let mut c = 1.0 - white[i] * (1.0 - keep[i]);
            if let Some(b) = &bare {
                c = c.min(1.0 - smooth(0.36, 0.64, b[i]) * (1.0 - keep[i]));
            }
            c = c.min(1.0 - line[i]).max(black[i]).min(1.0 - pale[i]);
            if let Some((sen, soba, hoka, hada)) = &kao {
                // 線の太さは、少しだけ変える
                let hoso = 0.12 * (noise((i % w) as f32 / ppm * 0.5, (i / w) as f32 / ppm * 0.5, 80) - 0.5);
                c = lerp(c, smooth(0.28 + hoso, 0.56 + hoso, sen[i]), smooth(0.002, 0.02, soba[i]) * smooth(0.02, 0.002, hoka[i]) * smooth(0.02, 0.1, hada[i]));
            }
            if !set.frame {
                return c;
            }
            // 板の端は、少し欠ける
            let (x, y) = ((i % w) as f32 / ppm, (i / w) as f32 / ppm);
            let e = x.min(y).min(w as f32 / ppm - x).min(h as f32 / ppm - y);
            c * smooth(0.0, 0.25, e - 0.7 * fbm(x * 0.25, y * 0.25, 88, 3) + 0.1)
        })
        .collect();
    drop_specks(&mut c, w, &black, (0.16 * ppm * ppm) as usize);
    (c, kijun)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_agrees_with_checking_every_triangle() {
        let r = |i: i32, k: u32| hash(i, 7, k) * 10.0;
        let tri: Vec<([V3; 3], u32)> = (0..60_000)
            .map(|i| {
                let c = v3(r(i, 1), r(i, 2), r(i, 3));
                (std::array::from_fn(|k| c + v3(r(i, 4 + k as u32), r(i, 8 + k as u32), r(i, 12 + k as u32)) * 0.03), (i % 3) as u32)
            })
            .collect();
        let thin = [0.0, 0.5, 0.0];
        let all = Ki::new(tri.clone());
        // 1 枚ずつの木を順に通した答えと比べる
        for i in 0..12 {
            let (o, d) = (v3(r(i, 21), r(i, 22), -1.0), (v3(r(i, 23), r(i, 24), 11.0) - v3(r(i, 21), r(i, 22), -1.0)).unit());
            let one: f32 = tri.iter().map(|t| Ki::new(vec![*t]).pass(o, d, 5.0, &thin)).product();
            let one = if one < 0.02 { 0.0 } else { one };
            assert!((all.pass(o, d, 5.0, &thin) - one).abs() < 1e-5);
        }
    }

    #[test]
    fn only_small_black_specks_are_dropped() {
        // 10×4 の板に、2 画素の粒、線の上の 2 画素の粒、6 画素の島
        let mut c = vec![0.0; 40];
        let isle = [6, 7, 8, 16, 17, 18];
        [0, 1, 30, 31].iter().chain(&isle).for_each(|&i| c[i] = 1.0);
        let mut hold = vec![0.0; 40];
        hold[31] = 1.0;
        drop_specks(&mut c, 10, &hold, 3);
        assert!(c[0] == 0.0 && c[1] == 0.0 && c[30] == 1.0 && c[31] == 1.0 && isle.iter().all(|&i| c[i] == 1.0));
    }

    #[test]
    fn 月は少しだけ数える() {
        let maru = |x: f32, y: f32, r: f32| (0..24).map(|i| (i as f32 / 24.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (x + c * r, y + s * r)).collect::<Vec<_>>();
        let kazoe = |v: &[Vec<(f32, f32)>]| tsuki(v, 0.5, &|k| v.iter().enumerate().filter(|x| x.0 != k).map(|x| circle(x.1).2).collect(), &|_, _| false);
        let tsuki1 = kazoe(&[maru(50.0, 40.0, 12.0)]);
        assert!(tsuki1.len() == 1 && tsuki1[0].3 == 1.0);
        // 小さな星が一緒にあっても、月だけを数える
        let mut hosi: Vec<_> = (0..40).map(|i| maru(i as f32 * 8.0, 20.0, 1.0)).collect();
        assert!(kazoe(&hosi).is_empty());
        hosi.push(maru(50.0, 40.0, 12.0));
        let v = kazoe(&hosi);
        assert!(v.len() == 1 && v[0].3 == 1.0 && (v[0].0 - 50.0).abs() < 0.1);
        // 細長い火の粉の中に、丸く見えるものが少しあっても、月ではない
        let mut hi: Vec<_> = (0..30).map(|i| (0..20).map(|k| (i as f32 * 9.0, 0.3 * k as f32)).collect()).collect();
        hi.push(maru(50.0, 40.0, 2.0));
        assert!(kazoe(&hi).is_empty());
        // 大きさのばらつく雪では、いちばん大きな粒も月ではない。本物の月は、雪が降っていても月
        let mut yuki: Vec<_> = (0..60).map(|i| maru(i as f32 * 8.0, 20.0, 0.6 + (i * 7 % 10) as f32 * 0.08)).collect();
        yuki.push(maru(50.0, 40.0, 2.0));
        assert!(kazoe(&yuki).is_empty());
        yuki.push(maru(90.0, 60.0, 8.0));
        assert!(kazoe(&yuki).len() == 1);
        // 細長い火の粉は、月ではない
        assert!(kazoe(&[(0..40).map(|i| (i as f32, 0.3 * i as f32)).collect()]).is_empty());
    }

    #[test]
    fn the_sun_behind_a_tree_keeps_its_center() {
        // 右の半分だけ見えている円
        let p: Vec<(f32, f32)> = (-8..=8).map(|k| (k as f32 * 0.18).sin_cos()).map(|(s, c)| (30.0 + 5.0 * c, 20.0 + 5.0 * s)).collect();
        let (x, y, r) = circle(&p);
        assert!((x - 30.0).abs() < 0.01 && (y - 20.0).abs() < 0.01 && (r - 5.0).abs() < 0.01);
    }

    #[test]
    fn smooth_normals_stay_near_the_face() {
        let g = v3(0.0, 0.0, 1.0);
        // 少しだけ傾いた向きは、そのまま。大きく傾いた向きは、同じ側の決まった角度まで戻す
        let near = v3(0.2, 0.0, 1.0).unit();
        assert!((osaeru(near, g) - near).len() < 1e-6);
        let far = osaeru(v3(1.0, 0.0, 0.1).unit(), g);
        assert!((far.dot(g) - 0.88).abs() < 1e-5 && (far.len() - 1.0).abs() < 1e-5 && far.x > 0.0);
        assert!((osaeru(-g, g) + g).len() < 1e-6);
    }

    #[test]
    fn 葉のかたまりは_いちばん近い中心に付く() {
        for i in 0..200 {
            let r = |k: u32| hash(i, 5, k) * 40.0 - 20.0;
            let p = v3(r(1), r(2), r(3));
            let (c, f1, f2) = katamari(p);
            assert!((c - p).len() == f1 && f1 <= f2 && f1 < 1.8);
            // 中心のすぐそばは、同じかたまりになる
            assert!((katamari(c + v3(1e-3, 0.0, 0.0)).0 - c).len() < 1e-4);
        }
    }

    #[test]
    fn darkness_follows_the_setting() {
        let x: Vec<f32> = (0..1000).map(|i| (i as f32 / 1000.0).powi(2)).collect();
        let mean = |w: f32| {
            let g = gamma(&x, w);
            x.iter().map(|&x| level(x, g)).sum::<f32>() / 1000.0
        };
        assert!((mean(0.3) - 0.3).abs() < 0.01 && (mean(0.5) - 0.5).abs() < 0.01);
    }
}
