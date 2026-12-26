//! Blender から渡された場面を描く。
//! 色版の組み合わせは、素材の色にいちばん近く摺れるものを 16 通りから選ぶ。陰は、さらに版を重ねて付ける。

use crate::carve::*;
use crate::ink::*;
use crate::math::*;
use crate::scene::Stroke;
use crate::suri::*;
use crate::view::{Cam, View};
use rayon::prelude::*;
use std::collections::HashMap;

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
    /// 0 なし、1 上が濃い、2 下が濃い
    bokashi: u32,
    /// すぐ裏の物を透かすか。0 透かさない、1 透かす、2 平らで広い物（障子紙など）だけ透かす
    sukeru: u32,
}

/// 版の組み合わせごとの、摺り上がりの色（線形の sRGB）。彫る版は摺る力では変わらないので、ふつうの力（1）で比べる
fn combos(inks: &[Ink; N], order: &[usize; N]) -> [[f32; 3]; 16] {
    let (t, paper) = (ToRgb::new(), washi());
    std::array::from_fn(|m| {
        let mut s = paper;
        for &p in order {
            if p != KEY && m >> (p - 1) & 1 == 1 {
                s = std::array::from_fn(|b| lay(s[b], inks[p].k[b], inks[p].s[b], 1.0));
            }
        }
        t.rgb(&s)
    })
}

/// 色にいちばん近く摺れる組み合わせ。must の版は必ず使う
fn nearest(c: [f32; 3], table: &[[f32; 3]; 16], must: u32) -> u32 {
    // 目の感じ方に近い Oklab の距離で比べる
    let lab = |c: [f32; 3]| {
        let c = c.map(|v| v.max(0.0));
        let m = |a: [f32; 3]| (a[0] * c[0] + a[1] * c[1] + a[2] * c[2]).cbrt();
        let (l, m, s) = (m([0.4122, 0.5363, 0.0515]), m([0.2119, 0.6807, 0.1074]), m([0.0883, 0.2817, 0.6300]));
        [0.2105 * l + 0.7936 * m - 0.0041 * s, 1.9780 * l - 2.4286 * m + 0.4506 * s, 0.0259 * l + 0.7828 * m - 0.8087 * s]
    };
    let a = lab(c);
    let d = |m: u32| {
        let b = lab(table[m as usize]);
        // 色みの違いは、明るさの違いより目立つので重くみる
        (a[0] - b[0]).powi(2) + 3.0 * ((a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)) + 0.0004 * m.count_ones() as f32
    };
    (0..16u32).filter(|m| m & must == must).min_by(|&x, &y| d(x).total_cmp(&d(y))).unwrap()
}

struct BlenderPlan<'a> {
    v: &'a View,
    /// 画素 → 素材（空は u32::MAX）
    mat: Vec<u32>,
    dark: Vec<bool>,
    /// 墨の線 1 本で彫る、細い物
    bar: &'a [bool],
    mats: &'a [Material],
    /// 素材ごとの [明るい所の版, 陰の版]
    set: Vec<[u32; 2]>,
    /// 素材ごとの、絵の中の上端と下端（mm）
    span: Vec<(f32, f32)>,
    sky: u32,
    line: f32,
    power: f32,
    /// 線の太さの基準にする距離
    near: f32,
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
            m => self.set[m as usize][self.dark[i] as usize] >> (p - 1) & 1 == 1,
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
        let (a, b) = self.span[m as usize];
        let t = (y - a) / (b - a).max(1e-3);
        match self.mats[m as usize].bokashi {
            1 => smooth(0.95, 0.0, t) * 0.92 + 0.08,
            2 => smooth(0.05, 1.0, t) * 0.92 + 0.08,
            _ => 1.0,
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
        if !has(front) {
            return 0.0;
        }
        let sky = ma == u32::MAX || mb == u32::MAX;
        // 平らな面では、画面の上の inv の差がどこでも同じ。隣の差より大きく跳んだ所だけが段差
        let step = (v.inv[a] - v.inv[b]).abs() - (v.inv[a] - v.inv[da]).abs().max((v.inv[b] - v.inv[db]).abs());
        let n = v.inv[a].max(v.inv[b]);
        let d = v.dist(if v.inv[a] >= v.inv[b] { a } else { b });
        let jump = sky || if v.cam.persp { step > n * 0.025 } else { step > self.near * 0.017 };
        if v.label[a] == v.label[b] && !jump {
            return 0.0;
        }
        let far = if v.cam.persp { (self.near / d.max(1e-6)).powf(0.4).clamp(0.38, 1.15) } else { 1.0 };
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
        Ok(Geometry { pos, nor, tm, to, strokes, parts: None })
    }
}

fn open(path: &str) -> Result<Rd, String> {
    Ok(Rd { b: std::fs::read(path).map_err(|e| format!("{path}: {e}"))?, i: 0 })
}

/// F12: 条件と形を続けて書いた 1 つのファイルを描く
pub fn run(input: &str, output: &str, dir: Option<&str>) -> Result<(), String> {
    draw(&mut open(input)?, None, output, dir)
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
                Some(g) => open(c).and_then(|mut r| draw(&mut r, Some(g), o, None)),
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

fn draw(r: &mut Rd, geo: Option<&mut Geometry>, output: &str, dir: Option<&str>) -> Result<(), String> {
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
    let vm: [f32; 12] = r.fs()?;
    let same = vm == [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let turn = |p: V3| if same { p } else { v3(vm[0] * p.x + vm[1] * p.y + vm[2] * p.z, vm[4] * p.x + vm[5] * p.y + vm[6] * p.z, vm[8] * p.x + vm[9] * p.y + vm[10] * p.z) };
    let move_ = |p: V3| if same { p } else { turn(p) + v3(vm[3], vm[7], vm[11]) };
    let persp = r.u()? == 1;
    // 投影行列の要る所だけ: x = p0 X + p1 Z' + p2、y = p3 Y + p4 Z' + p5（透視なら奥行きで割る。Z' = −奥行き）
    let p: [f32; 6] = r.fs()?;
    let [near, up_x, up_y, up_z] = r.fs()?;
    let light = V3::unit(v3(r.f()?, r.f()?, r.f()?));
    let sky = r.u()?;
    let [grain, baren, kami, zure, mura] = r.fs()?;
    let touch = Touch { grain, baren, paper: kami, zure, mura };
    let [line, crease, power, hoso] = r.fs()?;
    let mut inks = [sumi(); N];
    let mut force = [1.0; N];
    for (k, f) in inks.iter_mut().zip(force.iter_mut()) {
        let kind = r.u()?;
        *k = pigment(kind, r.f()?).ok_or("知らない絵具の番号です")?;
        *f = r.f()?;
    }
    let order = [KEY, KI, USU, BENI, KOI];
    let mut mats = vec![];
    for _ in 0..r.u()? {
        let rgb = r.fs()?;
        let (auto, mask, line, shade, bokashi, sukeru) = (r.u()?, r.u()?, r.u()?, r.u()?, r.u()?, r.u()?);
        mats.push(Material { rgb, plates: (auto == 0).then_some(mask & 15), line: line == 1, shade: shade == 1, bokashi, sukeru });
    }
    let mut own = None;
    let geo = match geo {
        Some(g) => g,
        None => own.insert(Geometry::read(r)?),
    };
    if geo.parts.as_ref().is_none_or(|p| p.0 != crease) {
        geo.parts = Some((crease, parts(&geo.pos, &geo.tm, &geo.to, crease)));
    }
    let (pos, nor, tm, part) = (&geo.pos, &geo.nor, &geo.tm, &geo.parts.as_ref().unwrap().1);
    let nt = tm.len();
    if tm.par_iter().any(|&m| m as usize >= mats.len()) {
        return Err("素材の番号が正しくありません".into());
    }
    let strokes: Vec<Stroke> =
        geo.strokes.iter().map(|p| Stroke { p: p.iter().map(|&p| move_(p)).collect(), w: 0.30 * line, blue: false, water: false }).collect();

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
    let hz = if hz.is_finite() { hz.clamp(hmm * 0.3, hmm) } else { hmm };

    let mut v = View { w, h, ppm, horizon: hz, label: vec![0; w * h], inv: vec![0.0; w * h], cam };
    let mut mat = vec![u32::MAX; w * h];
    let mut obj = vec![u32::MAX; w * h];
    let mut lit = vec![0.0f32; w * h];
    let push = &push_back(pos, tm, &geo.to, &mats);
    // 先に、写る三角形だけを画面の上に投影しておく
    struct Flat {
        t: u32,
        q: [(f32, f32, f32); 3],
        /// 角ごとの光の当たり方と、奥行きの逆数（平行投影では 1）
        n: [f32; 3],
        z: [f32; 3],
    }
    let flats: Vec<Flat> = (0..nt)
        .into_par_iter()
        .flat_map_iter(|t| {
            let q: [V3; 3] = std::array::from_fn(|k| move_(pt(pos, t * 9 + k * 3)));
            let n: [f32; 3] = std::array::from_fn(|k| turn(pt(nor, t * 9 + k * 3)).dot(light));
            // カメラの手前で切る。残りは 3 角形か 4 角形
            let (mut poly, mut c) = ([(V3::default(), 0.0f32); 4], 0);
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
                    poly[c] = (p, lerp(na, nb, u));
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
        .zip(obj.par_chunks_mut(w * band))
        .enumerate()
        .for_each(|(b, (((label, inv), (mat, lit)), obj))| {
            for f in &flats {
                crate::view::fill(f.q, w, b * band, inv, |i, w| {
                    label[i] = part[f.t as usize];
                    mat[i] = tm[f.t as usize];
                    obj[i] = geo.to[f.t as usize];
                    // 透視では、重みに奥行きの逆数を掛ける
                    let z: [f32; 3] = std::array::from_fn(|j| w[j] * f.z[j]);
                    lit[i] = (z[0] * f.n[0] + z[1] * f.n[1] + z[2] * f.n[2]) / (z[0] + z[1] + z[2]);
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
    for i in 0..w * h {
        if v.label[i] != old[i] {
            (mat[i], obj[i]) = owner[&v.label[i]];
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
    let set: Vec<[u32; 2]> = mats
        .iter()
        .map(|m| {
            let a = m.plates.unwrap_or_else(|| nearest(m.rgb, &table, 0));
            // 陰は、明るい所の版に別の版を重ねたもの
            let dark = m.rgb.map(|c| c * 0.45);
            [a, if m.shade { nearest(if m.plates.is_some() { table[a as usize].map(|c| c * 0.45) } else { dark }, &table, a) } else { a }]
        })
        .collect();
    let bin: Vec<f32> = lit.iter().map(|&l| (l < 0.05) as u8 as f32).collect();
    let dark = blur(&bin, w, h, 0.35 * ppm).iter().map(|&b| b > 0.5).collect();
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

    let plan = BlenderPlan { v: &v, mat, dark, bar: &bar, mats: &mats, set, span, sky, line, power, near };
    let mut blocks = carve(&plan, &strokes, &v, flags & 1 != 0, power);
    if bar.iter().any(|&b| b) {
        let m: Vec<f32> = bar.iter().map(|&b| b as u8 as f32).collect();
        // 角を刃の分だけ丸める
        let m = blur(&m, w, h, (0.10 * ppm).max(0.5));
        blocks[KEY].cut.par_iter_mut().zip(&m).for_each(|(c, &m)| *c = c.max(smooth(0.30, 0.60, m)));
    }
    if let Some(d) = dir {
        std::fs::create_dir_all(d).map_err(|e| format!("{d}: {e}"))?;
        crate::save_blocks(d, &v, &blocks)?;
    }
    let mut sheet = Sheet::new(&v, touch, margin);
    sheet.hajiki = 0.9 * power.min(1.0);
    for (n, &p) in order.iter().enumerate() {
        sheet.print(&v, &blocks[p], p, &inks[p], force[p], touch);
        if let Some(d) = dir {
            crate::save(&format!("{d}/suri_{}.png", n + 1), sheet.w, sheet.h, &sheet.rgb8(), ppm)?;
        }
    }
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
    fn plates_reproduce_their_own_color() {
        let inks = [sumi(), ai(0.62), beni(0.95), oudo(0.85), ai(2.1)];
        let t = combos(&inks, &[KEY, KI, USU, BENI, KOI]);
        // 白い物は紙のまま、版で出せる色はその版に
        assert_eq!(nearest([1.0, 1.0, 1.0], &t, 0), 0);
        for m in [1u32, 2, 4, 8, 5] {
            assert_eq!(nearest(t[m as usize], &t, 0), m);
        }
        assert_eq!(nearest([0.0; 3], &t, 4) & 4, 4);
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
