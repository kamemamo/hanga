//! SVG の書き出し: 彫った版の輪郭を、そのまま図形にする。
//! 錦絵は版 1 枚をレイヤー 1 枚に、白黒は黒い板の上に白い彫り跡を重ねる。木目や紙の目は図形にしない。

use crate::carve::*;
use crate::view::View;
use rayon::prelude::*;
use std::collections::HashMap;
use std::fmt::Write;

type P = (f32, f32);
/// 曲線のずれの上限（mm）
const ZURE: f32 = 0.035;
/// これより小さな図形は捨てる（画素）。ただし、細くても長い線は残す
const LEAST: f32 = 4.0;
const NAGASA: f32 = 8.0;
/// ぼかしを測る段の数
const DAN: usize = 13;
const NASHI: u32 = u32::MAX;
/// 絵具の名前。並びは src/ink.rs の pigment と同じ
pub const ENOGU: [&str; 15] = ["墨", "薄墨", "ベロ藍", "本藍", "露草", "紅", "蘇芳", "丹", "朱", "紅殻", "石黄", "鬱金", "藤黄", "黄土", "胡粉"];

/// 摺った紙の、sRGB の画素（8 bit）。余白 m を含む
pub struct Kami<'a> {
    pub rgb: &'a [u8],
    pub w: usize,
    pub m: usize,
}
impl Kami<'_> {
    /// 絵の画素 i（横 w）の色
    fn at(&self, i: usize, w: usize) -> [f64; 3] {
        let j = ((i / w + self.m) * self.w + i % w + self.m) * 3;
        std::array::from_fn(|a| self.rgb[j + a] as f64)
    }
    fn mean(&self, w: usize, on: impl Iterator<Item = usize>) -> Option<[f64; 3]> {
        let (mut s, mut n) = ([0.0; 3], 0.0);
        for i in on {
            let c = self.at(i, w);
            (0..3).for_each(|a| s[a] += c[a]);
            n += 1.0;
        }
        (n > 0.0).then(|| s.map(|v| v / n))
    }
}

fn hex(c: [f64; 3]) -> String {
    c.iter().fold("#".into(), |s, v| format!("{s}{:02x}", v.round().clamp(0.0, 255.0) as u8))
}

fn layer(name: &str, extra: &str, body: &str) -> String {
    // 名前は、SVGDraw と Inkscape がレイヤーとして読める形の両方で書く
    let id = name.replace(' ', "");
    format!("<g id=\"{id}\" data-layer=\"true\" data-name=\"{name}\" inkscape:groupmode=\"layer\" inkscape:label=\"{name}\"{extra}>\n{body}</g>\n")
}

pub struct Svg {
    w: usize,
    h: usize,
    /// 1 画素の mm と、余白の mm
    k: f32,
    margin: f32,
    defs: String,
    body: String,
    ue: String,
    /// その画素に、もう摺った色版の組
    shita: Vec<u8>,
}

impl Svg {
    pub fn new(v: &View, margin: f32, paper: &Kami) -> Svg {
        let (k, w, h) = (1.0 / v.ppm, v.w, v.h);
        let (pw, ph) = (w as f32 * k + 2.0 * margin, h as f32 * k + 2.0 * margin);
        let iro = hex(paper.mean(w, 0..w * h).unwrap_or([255.0; 3]));
        let body = layer("和紙", "", &format!("<rect width=\"{pw:.2}\" height=\"{ph:.2}\" fill=\"{iro}\"/>\n"));
        Svg { w, h, k, margin, defs: String::new(), body, ue: String::new(), shita: vec![0; w * h] }
    }

    /// 白黒の木版: 外側の輪は黒、中の輪は白。大きい順に重ねるので、彫り跡を 1 つずつ動かせる
    pub fn shiro(&mut self, cut: &[f32], mae: &Kami, ato: &Kami) {
        let w = self.w;
        let sumi = hex(ato.mean(w, (0..w * self.h).filter(|&i| cut[i] > 0.95)).unwrap_or([20.0; 3]));
        let kami = hex(mae.mean(w, 0..w * self.h).unwrap_or([255.0; 3]));
        let mut rings = outline(cut, w, self.h, 0.5);
        rings.retain(|r| mieru(r));
        rings.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
        let depth = kasanari(&rings);
        for d in 0..=depth.iter().max().copied().unwrap_or(0) {
            let name = match d {
                0 => "墨（彫り残した板）".to_string(),
                1 => "彫り跡".into(),
                2 => "彫り跡の中の墨".into(),
                _ => format!("{}（{}段目）", if d % 2 == 0 { "墨" } else { "彫り跡" }, d + 1),
            };
            let s: String = rings.par_iter().zip(&depth).filter(|r| *r.1 == d).map(|(r, _)| format!("<path d=\"{}\"/>\n", self.path(r))).collect();
            self.body += &layer(&name, &format!(" fill=\"{}\"", if d % 2 == 0 { &sumi } else { &kami }), &s);
        }
    }

    /// 主版: 絵では最初に摺るが、後の絵具をはじくので、いちばん上に置く
    pub fn omohan(&mut self, name: &str, cut: &[f32], ato: &Kami) {
        let w = self.w;
        let iro = hex(ato.mean(w, (0..w * self.h).filter(|&i| cut[i] > 0.95)).unwrap_or([20.0; 3]));
        self.ue = layer(name, &format!(" fill=\"{iro}\" fill-rule=\"evenodd\""), &self.matomari(&outline(&hosoi(cut, w, self.h), w, self.h, 0.5), ""));
    }

    /// 色版: 絵具の量が急に変わる所で図形に分け、色は図形ごとに、摺る前と後の紙から測る。key は主版の彫り残し
    pub fn irohan(&mut self, p: usize, name: &str, b: &Block, key: &[f32], mae: &Kami, ato: &Kami) {
        let (w, h) = (self.w, self.h);
        let (label, shin, hako) = wakeru(b, &self.shita, w, h);
        // 芯のない細い線は、縁のにじみで色が測れない。同じ版の、同じ濃さの広い所から色を取る
        let mut koi: HashMap<(u8, i32), [f64; 7]> = HashMap::new();
        for i in (0..w * h).filter(|&i| shin[i] && key[i] < 0.05) {
            tasu(koi.entry((self.shita[i], (b.ink[i] * 20.0) as i32)).or_default(), 1.0, mae.at(i, w), ato.at(i, w));
        }
        let mut jun: Vec<usize> = (0..hako.len()).collect();
        jun.sort_by_key(|&l| std::cmp::Reverse((hako[l][2] - hako[l][0]) * (hako[l][3] - hako[l][1])));
        let out: Vec<(String, String)> = jun
            .into_par_iter()
            .map(|l| {
                let me = l as u32;
                let [x0, y0, x1, y1] = hako[l];
                let naka = || (y0..=y1).flat_map(|y| y * w + x0..=y * w + x1).filter(|&i| label[i] == me);
                // 摺る前と後の色を、上から下へ測る
                let mut sum = [[0.0f64; 7]; DAN];
                for i in naka().filter(|&i| shin[i] && key[i] < 0.05) {
                    let g = (i / w - y0) as f64 / (y1 - y0).max(1) as f64 * (DAN - 1) as f64;
                    let d = (g as usize).min(DAN - 2);
                    let (t, a, b) = (g - d as f64, mae.at(i, w), ato.at(i, w));
                    tasu(&mut sum[d], 1.0 - t, a, b);
                    tasu(&mut sum[d + 1], t, a, b);
                }
                if sum.iter().map(|s| s[6]).sum::<f64>() < 60.0 {
                    let (mut top, mut kazu) = (0.0f32, [0usize; 256]);
                    for i in naka() {
                        top = top.max(b.ink[i]);
                        kazu[self.shita[i] as usize] += 1;
                    }
                    let n = (top * 20.0) as i32;
                    let u = (0..256).max_by_key(|&u| kazu[u]).unwrap() as u8;
                    let near = koi.iter().filter(|q| q.1[6] > 100.0).min_by_key(|(q, _)| ((q.0 != u) as i32 * 100 + (q.1 - n).abs(), q.0, q.1));
                    if let Some(q) = near {
                        sum = [[0.0; 7]; DAN];
                        sum[0] = *q.1;
                    } else if sum.iter().all(|s| s[6] == 0.0) {
                        naka().for_each(|i| tasu(&mut sum[0], 1.0, mae.at(i, w), ato.at(i, w)));
                    }
                }
                let hira = maku(&sum.iter().fold([0.0; 7], |a, s| std::array::from_fn(|i| a[i] + s[i])));
                let has: Vec<usize> = (0..DAN).filter(|&i| sum[i][6] > 20.0).collect();
                let v: Vec<([f64; 3], f64)> = has.iter().map(|&i| maku(&sum[i])).collect();
                let (lo, hi) = v.iter().fold((1.0f64, 0.0f64), |a, b| (a.0.min(b.1), a.1.max(b.1)));
                // 広い面では薄く見える紅のぼかしも、いちばん濃い段が見えるなら残す
                if hira.1.max(hi) < 0.015 {
                    return Default::default();
                }
                let mut defs = String::new();
                let fill = if v.len() > 1 && (hi - lo > 0.09 || hi - lo > 0.3 * hi) && (y1 - y0) as f32 * self.k > 3.0 {
                    let id = format!("bokashi{p}_{l}");
                    write!(defs, "<linearGradient id=\"{id}\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">").unwrap();
                    for (&i, c) in has.iter().zip(&v) {
                        write!(defs, "<stop offset=\"{:.3}\" stop-color=\"{}\" stop-opacity=\"{:.3}\"/>", i as f32 / (DAN - 1) as f32, hex(c.0), c.1).unwrap();
                    }
                    defs += "</linearGradient>\n";
                    format!(" fill=\"url(#{id})\"")
                } else {
                    format!(" fill=\"{}\" fill-opacity=\"{:.2}\"", hex(hira.0), hira.1)
                };
                (defs, self.matomari(&katachi(me, hako[l], &label, &b.cut, w, h), &fill))
            })
            .collect();
        let s: String = out.iter().map(|o| o.1.as_str()).collect();
        out.iter().for_each(|o| self.defs += &o.0);
        self.body += &layer(name, " fill-rule=\"evenodd\"", &s);
        self.shita.iter_mut().zip(&b.cut).for_each(|(s, &c)| *s |= ((c > 0.5) as u8) << p);
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        let (pw, ph) = (self.w as f32 * self.k + 2.0 * self.margin, self.h as f32 * self.k + 2.0 * self.margin);
        let mut s = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" width=\"{pw:.2}mm\" height=\"{ph:.2}mm\" viewBox=\"0 0 {pw:.2} {ph:.2}\">\n"
        );
        if !self.defs.is_empty() {
            write!(s, "<defs>\n{}</defs>\n", self.defs).unwrap();
        }
        s = s + &self.body + &self.ue + "</svg>\n";
        std::fs::write(path, s).map_err(|e| format!("{path}: {e}"))
    }

    fn path(&self, r: &[P]) -> String {
        let (a, c) = curve(r, (ZURE / self.k).max(0.3));
        let mut s = String::from("M");
        let put = |p: P, s: &mut String| {
            for v in [p.0, p.1] {
                let t = format!("{:.2}", v * self.k + self.margin);
                let t = t.trim_end_matches('0').trim_end_matches('.');
                if !t.starts_with('-') && s.ends_with(|c: char| c.is_ascii_digit()) {
                    s.push(' ');
                }
                *s += t;
            }
        };
        put(a, &mut s);
        s.push('C');
        c.iter().flatten().for_each(|&p| put(p, &mut s));
        s.push('Z');
        s
    }

    /// 外側の輪ごとに、中の穴と合わせて 1 つの図形にする
    fn matomari(&self, rings: &[Vec<P>], fill: &str) -> String {
        let mut rings: Vec<&Vec<P>> = rings.iter().filter(|r| mieru(r)).collect();
        rings.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
        let oya = oya(&rings);
        (0..rings.len())
            .into_par_iter()
            .filter(|&j| area(rings[j]) > 0.0)
            .map(|j| {
                let mut d = self.path(rings[j]);
                (j + 1..rings.len()).filter(|&n| oya[n] == Some(j)).for_each(|n| d += &self.path(rings[n]));
                format!("<path{fill} d=\"{d}\"/>\n")
            })
            .collect()
    }
}

/// 重み t で、摺る前と後の色を足す
fn tasu(s: &mut [f64; 7], t: f64, mae: [f64; 3], ato: [f64; 3]) {
    for a in 0..3 {
        s[a] += t * mae[a];
        s[a + 3] += t * ato[a];
    }
    s[6] += t;
}

/// 下の色を透かす膜として見た、色と濃さ。いちばん薄い膜を選ぶ
fn maku(s: &[f64; 7]) -> ([f64; 3], f64) {
    let r = (0..3).map(|a| s[a + 3] / s[a].max(1.0)).fold(1.0, f64::min);
    let mut al = (1.0 - r).clamp(0.0, 1.0);
    // 下を隠す絵具は、下の色より明るくなることがある。色が白を超えない濃さにする
    for a in 0..3 {
        let (u, v) = (s[a] / s[6].max(1e-9), s[a + 3] / s[6].max(1e-9));
        if v > u {
            al = al.max((v - u) / (255.0 - u).max(1.0));
        }
    }
    let al = al.min(1.0);
    if al < 0.004 {
        return ([255.0; 3], 0.0);
    }
    (std::array::from_fn(|a| ((s[a + 3] - s[a] * (1.0 - al)) / s[6] / al).clamp(0.0, 255.0)), al)
}

fn mieru(r: &[P]) -> bool {
    let b = hako(r);
    area(r).abs() >= LEAST || (area(r) > 0.0 && (b[2] - b[0]).max(b[3] - b[1]) >= NAGASA)
}

/// 大きい順に並んだ輪の、すぐ外側にある、向きの違う輪
fn oya<R: AsRef<[P]> + Sync>(rings: &[R]) -> Vec<Option<usize>> {
    let info: Vec<([f32; 4], bool)> = rings.par_iter().map(|r| (hako(r.as_ref()), area(r.as_ref()) > 0.0)).collect();
    (0..rings.len())
        .into_par_iter()
        .map(|i| {
            let q = rings[i].as_ref()[0];
            (0..i).rev().find(|&j| {
                let (b, side) = info[j];
                side != info[i].1 && q.0 >= b[0] && q.0 <= b[2] && q.1 >= b[1] && q.1 <= b[3] && inside(rings[j].as_ref(), q)
            })
        })
        .collect()
}
/// 何重に入っているか
fn kasanari(rings: &[Vec<P>]) -> Vec<usize> {
    let mut d = vec![0; rings.len()];
    for (i, o) in oya(rings).into_iter().enumerate() {
        d[i] = o.map_or(0, |o| d[o] + 1);
    }
    d
}

/// 分けた図形の輪郭。となりの図形に接していれば、番号の地図をならして、離れていれば、版の縁をそのまま使う
fn katachi(me: u32, [x0, y0, x1, y1]: [usize; 4], label: &[u32], cut: &[f32], w: usize, h: usize) -> Vec<Vec<P>> {
    let (bw, bh) = (x1 - x0 + 7, y1 - y0 + 7);
    let at = |x: usize, y: usize| (x + x0).checked_sub(3).zip((y + y0).checked_sub(3)).filter(|q| q.0 < w && q.1 < h).map(|q| q.1 * w + q.0);
    let (mut f, mut g) = (vec![0.0f32; bw * bh], vec![0.0f32; bw * bh]);
    let mut tonari = false;
    for j in 0..bw * bh {
        let Some(i) = at(j % bw, j / bw) else { continue };
        if label[i] == me {
            (f[j], g[j]) = (1.0, cut[i]);
            let x = i % w;
            tonari |= [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (i >= w, i.wrapping_sub(w)), (i + w < w * h, i + w)].iter().any(|&(ok, j)| ok && label[j] != NASHI && label[j] != me);
        } else if label[i] == NASHI {
            g[j] = cut[i].min(0.5);
        }
    }
    let rings = if tonari {
        f = narasu(&narasu(&f, bw, bh), bw, bh);
        // となりとのすき間に紙が見えないように、少し重ねる
        outline(&f, bw, bh, 0.42)
    } else {
        outline(&g, bw, bh, 0.5)
    };
    rings.into_iter().map(|r| r.into_iter().map(|q| (q.0 + x0 as f32 - 3.0, q.1 + y0 as f32 - 3.0)).collect()).collect()
}

/// 絵具の量が急に変わる所と、下に摺った版の組（shita）が変わる所で、版を分ける。
/// 画素ごとの番号、芯の画素か、番号ごとの囲み
fn wakeru(b: &Block, shita: &[u8], w: usize, h: usize) -> (Vec<u32>, Vec<bool>, Vec<[usize; 4]>) {
    let on: Vec<bool> = b.cut.iter().map(|&c| c > 0.5).collect();
    let shin: Vec<bool> = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            if !on[i] {
                return false;
            }
            let mut r = (f32::MAX, f32::MIN);
            for (dx, dy) in [(-2, 0), (2, 0), (0, -2), (0, 2), (0, 0)] {
                let (u, v) = (x + dx, y + dy);
                if u < 0 || v < 0 || u >= w as i32 || v >= h as i32 {
                    continue;
                }
                let j = v as usize * w + u as usize;
                if b.cut[j] < 0.95 || shita[j] != shita[i] {
                    return false;
                }
                r = (r.0.min(b.ink[j]), r.1.max(b.ink[j]));
            }
            r.1 - r.0 < 0.06
        })
        .collect();
    let around = |i: usize| [(i % w > 0, i.wrapping_sub(1)), (i % w + 1 < w, i + 1), (i >= w, i.wrapping_sub(w)), (i + w < w * h, i + w)].into_iter().filter(|q| q.0).map(|q| q.1);
    let mut label = vec![NASHI; w * h];
    let mut n = 0;
    // 先に芯のかたまりへ番号を付けて縁の画素へ広げ、芯のない細い物は後から別に数える
    for (pass, least) in [(&shin, 60), (&on, 4)] {
        let mut saki = vec![];
        let mut seen = vec![false; w * h];
        for s in 0..w * h {
            if seen[s] || label[s] != NASHI || !pass[s] {
                continue;
            }
            seen[s] = true;
            let (mut q, mut k) = (vec![s], 0);
            while k < q.len() {
                for j in around(q[k]) {
                    if !seen[j] && label[j] == NASHI && pass[j] {
                        seen[j] = true;
                        q.push(j);
                    }
                }
                k += 1;
            }
            if q.len() >= least {
                q.iter().for_each(|&i| label[i] = n);
                n += 1;
                saki.extend(q);
            }
        }
        let mut k = 0;
        while k < saki.len() {
            let i = saki[k];
            for j in around(i) {
                if label[j] == NASHI && on[j] {
                    label[j] = label[i];
                    saki.push(j);
                }
            }
            k += 1;
        }
    }
    let mut hako = vec![[usize::MAX, usize::MAX, 0, 0]; n as usize];
    for (i, &l) in label.iter().enumerate().filter(|q| *q.1 != NASHI) {
        let (b, x, y) = (&mut hako[l as usize], i % w, i / w);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    (label, shin, hako)
}

/// 値が level になる所の輪。内側を右に見て進む
fn outline(cut: &[f32], w: usize, h: usize, level: f32) -> Vec<Vec<P>> {
    let gw = w + 2;
    let at = |x: usize, y: usize| if x == 0 || y == 0 || x > w || y > h { 0.0 } else { cut[(y - 1) * w + x - 1] };
    let mut link: Vec<(usize, usize)> = vec![];
    for y in 0..h + 1 {
        for x in 0..w + 1 {
            let c = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
            let k = (0..4).fold(0, |k, i| k | ((c[i] > level) as usize) << i);
            if k == 0 || k == 15 { continue }
            let i = y * gw + x;
            let [t, r, b, l] = [2 * i, 2 * (i + 1) + 1, 2 * (i + gw), 2 * i + 1];
            let mid = c.iter().sum::<f32>() > 4.0 * level;
            match k {
                1 => link.push((l, t)),
                2 => link.push((t, r)),
                3 => link.push((l, r)),
                4 => link.push((r, b)),
                5 if mid => link.extend([(l, b), (r, t)]),
                5 => link.extend([(l, t), (r, b)]),
                6 => link.push((t, b)),
                7 => link.push((l, b)),
                8 => link.push((b, l)),
                9 => link.push((b, t)),
                10 if mid => link.extend([(t, l), (b, r)]),
                10 => link.extend([(t, r), (b, l)]),
                11 => link.push((b, r)),
                12 => link.push((r, l)),
                13 => link.push((r, t)),
                _ => link.push((t, l)),
            }
        }
    }
    let point = |e: usize| {
        let (x, y) = (e / 2 % gw, e / 2 / gw);
        let (u, v) = if e % 2 == 0 { (x + 1, y) } else { (x, y + 1) };
        let (a, b) = (at(x, y), at(u, v));
        let t = (level - a) / (b - a);
        (x as f32 + (u as f32 - x as f32) * t - 0.5, y as f32 + (v as f32 - y as f32) * t - 0.5)
    };
    let mut next: HashMap<usize, usize> = link.iter().copied().collect();
    let mut out = vec![];
    for (s, _) in link {
        let (mut ring, mut e) = (vec![], s);
        while let Some(n) = next.remove(&e) {
            ring.push(point(e));
            e = n;
        }
        if ring.len() > 2 { out.push(ring) }
    }
    out
}

/// 符号つきの広さ
fn area(p: &[P]) -> f32 {
    let o = p[0];
    (0..p.len()).map(|i| { let (a, b) = (p[i], p[(i + 1) % p.len()]); (a.0 - o.0) * (b.1 - o.1) - (b.0 - o.0) * (a.1 - o.1) }).sum::<f32>() * -0.5
}
fn inside(p: &[P], q: P) -> bool {
    let mut on = false;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a.1 > q.1) != (b.1 > q.1) && q.0 < (b.0 - a.0) * (q.1 - a.1) / (b.1 - a.1) + a.0 { on = !on }
    }
    on
}
fn hako(p: &[P]) -> [f32; 4] {
    p.iter().fold([1e9, 1e9, -1e9, -1e9], |b, q| [b[0].min(q.0), b[1].min(q.1), b[2].max(q.0), b[3].max(q.1)])
}

fn sub(a: P, b: P) -> P { (a.0 - b.0, a.1 - b.1) }
fn add(a: P, b: P, k: f32) -> P { (a.0 + b.0 * k, a.1 + b.1 * k) }
fn dot(a: P, b: P) -> f32 { a.0 * b.0 + a.1 * b.1 }
fn unit(a: P) -> P { let l = dot(a, a).sqrt().max(1e-9); (a.0 / l, a.1 / l) }

/// 点の列に、3 次のベジエを当てる（Schneider の方法）。out には制御点 2 つと終点を足す
fn fit(p: &[P], t1: P, t2: P, out: &mut Vec<[P; 3]>, tol: f32, deep: u32) {
    let n = p.len();
    let (a, b) = (p[0], p[n - 1]);
    let l = dot(sub(b, a), sub(b, a)).sqrt();
    if n == 2 {
        out.push([add(a, t1, l / 3.0), add(b, t2, l / 3.0), b]);
        return;
    }
    let mut u = vec![0.0f32; n];
    for i in 1..n { let d = sub(p[i], p[i - 1]); u[i] = u[i - 1] + dot(d, d).sqrt() }
    let all = u[n - 1].max(1e-9);
    u.iter_mut().for_each(|v| *v /= all);
    let mut worst = (0.0, n / 2);
    for _ in 0..5 {
        let (mut c, mut x) = ([0.0f32; 3], [0.0f32; 2]);
        for i in 0..n {
            let (t, s) = (u[i], 1.0 - u[i]);
            let (b0, b1, b2, b3) = (s * s * s, 3.0 * t * s * s, 3.0 * t * t * s, t * t * t);
            let (v1, v2) = ((t1.0 * b1, t1.1 * b1), (t2.0 * b2, t2.1 * b2));
            c[0] += dot(v1, v1); c[1] += dot(v1, v2); c[2] += dot(v2, v2);
            let r = add(add(p[i], a, -(b0 + b1)), b, -(b2 + b3));
            x[0] += dot(v1, r); x[1] += dot(v2, r);
        }
        let det = c[0] * c[2] - c[1] * c[1];
        let (mut k1, mut k2) = ((x[0] * c[2] - x[1] * c[1]) / det, (c[0] * x[1] - c[1] * x[0]) / det);
        if !(det.abs() > 1e-9 && k1 > 1e-3 * l && k2 > 1e-3 * l && k1 < 3.0 * all && k2 < 3.0 * all) { (k1, k2) = (l / 3.0, l / 3.0) }
        let (c1, c2) = (add(a, t1, k1), add(b, t2, k2));
        worst = (0.0, n / 2);
        for i in 1..n - 1 {
            let (t, s) = (u[i], 1.0 - u[i]);
            let q = (s * s * s * a.0 + 3.0 * t * s * s * c1.0 + 3.0 * t * t * s * c2.0 + t * t * t * b.0, s * s * s * a.1 + 3.0 * t * s * s * c1.1 + 3.0 * t * t * s * c2.1 + t * t * t * b.1);
            let d = sub(q, p[i]);
            let e = dot(d, d).sqrt();
            if e > worst.0 { worst = (e, i) }
            // 曲線の上の、いちばん近い所へ寄せる
            let d1 = add(add((0.0, 0.0), sub(c1, a), 3.0 * s * s), add(add((0.0, 0.0), sub(c2, c1), 6.0 * s * t), sub(b, c2), 3.0 * t * t), 1.0);
            u[i] = (t - dot(d, d1) / dot(d1, d1).max(1e-6)).clamp(0.0, 1.0);
        }
        if worst.0 <= tol {
            out.push([c1, c2, b]);
            return;
        }
        if worst.0 > tol * 6.0 { break }
    }
    if deep > 40 { out.push([add(a, t1, l / 3.0), add(b, t2, l / 3.0), b]); return }
    let m = worst.1.clamp(1, n - 2);
    let t = unit(sub(p[m.saturating_sub(2)], p[(m + 2).min(n - 1)]));
    fit(&p[..=m], t1, t, out, tol, deep + 1);
    fit(&p[m..], (-t.0, -t.1), t2, out, tol, deep + 1);
}

/// 輪を、刃の角を残して曲線にする
fn curve(r: &[P], tol: f32) -> (P, Vec<[P; 3]>) {
    let n = r.len();
    let at = |i: isize| r[i.rem_euclid(n as isize) as usize];
    let k = 4.min(n as isize / 4).max(1);
    let turn: Vec<f32> = (0..n as isize).map(|i| dot(unit(sub(at(i), at(i - k))), unit(sub(at(i + k), at(i))))).collect();
    let mut kado: Vec<usize> = (0..n).filter(|&i| turn[i] < 0.55 && (-k..=k).all(|d| { let j = (i as isize + d).rem_euclid(n as isize) as usize; turn[i] < turn[j] || (turn[i] == turn[j] && i <= j) })).collect();
    // 画素の段を、角を動かさずにならす
    let mut r = r.to_vec();
    for _ in 0..6 {
        let q = r.clone();
        for i in 0..n {
            if turn[i] < 0.75 || n < 24 { continue }
            let (a, b) = (q[(i + n - 1) % n], q[(i + 1) % n]);
            r[i] = ((a.0 + 2.0 * q[i].0 + b.0) / 4.0, (a.1 + 2.0 * q[i].1 + b.1) / 4.0);
        }
    }
    let r = &r[..];
    let at = |i: isize| r[i.rem_euclid(n as isize) as usize];
    let smooth = kado.is_empty();
    if smooth { kado.push(0) }
    let mut out = vec![];
    for (j, &s) in kado.iter().enumerate() {
        let e = if j + 1 < kado.len() { kado[j + 1] } else { kado[0] + n };
        let q: Vec<P> = (s..=e).map(|i| r[i % n]).collect();
        let m = q.len();
        if m < 2 { continue }
        let (t1, t2) = if smooth { let t = unit(sub(at(2), at(-2))); (t, (-t.0, -t.1)) } else { (unit(sub(q[2.min(m - 1)], q[0])), unit(sub(q[m - 1 - 2.min(m - 1)], q[m - 1]))) };
        fit(&q, t1, t2, &mut out, tol, 0);
    }
    (r[kado[0]], out)
}

/// 1 画素に満たない細い線は、画素の並びとのずれで濃い所と薄い所が交互に出て、輪郭が途切れる。薄い所を持ち上げてつなぐ
fn hosoi(cut: &[f32], w: usize, h: usize) -> Vec<f32> {
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            if cut[i] < 0.03 || cut[i] > 0.5 {
                return cut[i];
            }
            let top = (y.saturating_sub(2)..(y + 3).min(h)).flat_map(|v| &cut[v * w + x.saturating_sub(2)..v * w + (x + 3).min(w)]).fold(0.0f32, |a, &b| a.max(b));
            if top < 0.75 { cut[i].max((cut[i] / 0.24).sqrt().min(1.0)) } else { cut[i] }
        })
        .collect()
}

/// 3×3 の重みつき平均
fn narasu(f: &[f32], w: usize, h: usize) -> Vec<f32> {
    let g = |x: i32, y: i32| if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 { 0.0 } else { f[y as usize * w + x as usize] };
    (0..w * h).map(|i| { let (x, y) = ((i % w) as i32, (i / w) as i32); (4.0 * g(x, y) + 2.0 * (g(x - 1, y) + g(x + 1, y) + g(x, y - 1) + g(x, y + 1)) + g(x - 1, y - 1) + g(x + 1, y - 1) + g(x - 1, y + 1) + g(x + 1, y + 1)) / 16.0 }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maru(w: usize, cx: f32, cy: f32, r: f32) -> Vec<f32> {
        (0..w * w).map(|i| (r - ((i % w) as f32 + 0.5 - cx).hypot((i / w) as f32 + 0.5 - cy) + 0.5).clamp(0.0, 1.0)).collect()
    }

    #[test]
    fn 輪郭は画素より細かく元の形をなぞる() {
        let rings = outline(&maru(100, 50.0, 50.0, 30.0), 100, 100, 0.5);
        assert_eq!(rings.len(), 1);
        assert!(area(&rings[0]) > 0.0);
        let (_, c) = curve(&rings[0], 0.3);
        assert!(c.len() <= 12, "点が多すぎる: {}", c.len());
        assert!(c.iter().all(|b| ((b[2].0 - 50.0).hypot(b[2].1 - 50.0) - 30.0).abs() < 0.4));
    }

    #[test]
    fn 四角の角は丸めない() {
        let m: Vec<f32> = (0..10000).map(|i| ((20..80).contains(&(i % 100)) && (30..70).contains(&(i / 100))) as u8 as f32).collect();
        let (_, c) = curve(&outline(&m, 100, 100, 0.5)[0], 0.3);
        for k in [(20.0f32, 30.0f32), (80.0, 30.0), (80.0, 70.0), (20.0, 70.0)] {
            assert!(c.iter().any(|b| (b[2].0 - k.0).hypot(b[2].1 - k.1) < 1.0));
        }
    }

    #[test]
    fn 画素より細い線も残る() {
        let mut m = vec![0.0f32; 10000];
        // 太さ 0.2 画素の、ゆるく傾いた線
        engrave(&mut m, 100, 100, &[(10.0, 40.0), (90.0, 52.0)], &[0.2, 0.2]);
        assert!(outline(&m, 100, 100, 0.5).len() > 1);
        assert_eq!(outline(&hosoi(&m, 100, 100), 100, 100, 0.5).len(), 1);
    }

    #[test]
    fn 穴の中の島は三重に数える() {
        let (a, b, c) = (maru(100, 50.0, 50.0, 40.0), maru(100, 50.0, 50.0, 25.0), maru(100, 50.0, 50.0, 10.0));
        let m: Vec<f32> = (0..10000).map(|i| a[i] - b[i] + c[i]).collect();
        let mut r = outline(&m, 100, 100, 0.5);
        r.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
        assert_eq!(kasanari(&r), [0, 1, 2]);
    }

    #[test]
    fn 絵具の量と下の版の変わり目で分ける() {
        let b = Block { cut: vec![1.0; 10000], ink: (0..10000).map(|i| if i % 100 < 50 { 0.3 } else { 0.9 }).collect() };
        let (l, _, h) = wakeru(&b, &vec![0; 10000], 100, 100);
        assert_eq!(h.len(), 2);
        assert!(l.iter().all(|&l| l != NASHI));
        let shita: Vec<u8> = (0..10000).map(|i| (i / 100 < 50) as u8).collect();
        assert_eq!(wakeru(&b, &shita, 100, 100).2.len(), 4);
    }

    #[test]
    fn 膜の色は下の色に重ねると元に戻る() {
        for (u, v) in [([246.0, 243.0, 231.0], [110.0, 160.0, 200.0]), ([20.0, 20.0, 60.0], [200.0, 190.0, 180.0])] {
            let (c, al) = maku(&[u[0], u[1], u[2], v[0], v[1], v[2], 1.0]);
            (0..3).for_each(|a| assert!((u[a] * (1.0 - al) + c[a] * al - v[a]).abs() < 1.0));
        }
    }
}
