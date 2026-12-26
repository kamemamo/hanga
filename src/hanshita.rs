//! 版下: 描いた版を、板に彫れる形にして書き出す。
//! 実寸（mm）の輪郭を、鏡映しにして、見当を付けて SVG にする。細すぎる線は太らせ、狭すぎる隙間は埋める。

use crate::carve::*;
use crate::ink::*;
use crate::math::*;
use crate::suri::*;
use crate::view::View;
use rayon::prelude::*;
use std::collections::HashMap;
use std::fmt::Write;

pub struct Horu {
    pub dir: String,
    /// 彫れるいちばん細い線と隙間（mm）。0 なら直さない
    pub hoso: f32,
    /// 鏡映しにする（板に描く向き）
    pub kagami: bool,
}

/// 書き出すときの細かさ（1 mm あたりの画素）
pub const FINE: f32 = 14.0;
/// 紙のまわりに残す板の幅（mm）
const FUCHI: f32 = 15.0;

/// 細い線は画素を満たしきらないので、これより濃ければ線とみなす
const THIN: f32 = 0.35;

/// 近い点までの距離。on の画素の中心から測る
fn distance(on: &[bool], w: usize, h: usize) -> Vec<f32> {
    // 縦に数えてから、行ごとに放物線の下側をたどる
    const FAR: f32 = 1e9;
    let mut g = vec![FAR; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            g[i] = if on[i] { 0.0 } else if y > 0 { g[i - w] + 1.0 } else { FAR };
        }
    }
    for i in (0..w * (h - 1)).rev() {
        g[i] = g[i].min(g[i + w] + 1.0);
    }
    g.par_chunks_mut(w).for_each(|row| {
        let f: Vec<f64> = row.iter().map(|&d| if d >= FAR { 1e18 } else { (d as f64).powi(2) }).collect();
        let (mut v, mut z) = (vec![0usize; w], vec![0.0f64; w + 1]);
        let mut k = 0;
        (z[0], z[1]) = (f64::MIN, f64::MAX);
        for q in 1..w {
            let cross = |p: usize| ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2 * (q - p)) as f64;
            let mut s = cross(v[k]);
            while k > 0 && s <= z[k] {
                k -= 1;
                s = cross(v[k]);
            }
            if s > z[k] {
                k += 1;
                v[k] = q;
                z[k] = s;
            } else {
                v[k] = q;
            }
            z[k + 1] = f64::MAX;
        }
        k = 0;
        for (q, o) in row.iter_mut().enumerate() {
            while z[k + 1] < q as f64 {
                k += 1;
            }
            *o = ((q as f64 - v[k] as f64).powi(2) + f[v[k]]).sqrt().min(1e9) as f32;
        }
    });
    g
}

/// 細い所を、幅 1 画素の芯になるまで両側から削る。太い所は途中でやめるので、太いまま残る
fn core(on: &[bool], w: usize, h: usize, times: usize) -> Vec<bool> {
    let mut a = on.to_vec();
    for t in 0..times * 2 {
        let drop: Vec<usize> = (0..w * h)
            .into_par_iter()
            .filter(|&i| {
                let (x, y) = (i % w, i / w);
                if !a[i] || x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                    return false;
                }
                // 上から時計回り
                let n = [i - w, i - w + 1, i + 1, i + w + 1, i + w, i + w - 1, i - 1, i - w - 1].map(|j| a[j]);
                let b = n.iter().filter(|&&v| v).count();
                let c = (0..8).filter(|&k| !n[k] && n[(k + 1) % 8]).count();
                (2..=6).contains(&b)
                    && c == 1
                    && if t % 2 == 0 { !(n[0] && n[2] && n[4]) && !(n[2] && n[4] && n[6]) } else { !(n[0] && n[2] && n[6]) && !(n[0] && n[4] && n[6]) }
            })
            .collect();
        if drop.is_empty() && t % 2 == 1 {
            break;
        }
        for i in drop {
            a[i] = false;
        }
    }
    a
}

/// 値が level より大きい側（side が偽なら小さい側）の、小さなかたまり（limit に入り切り、面積 area 未満）の画素
fn specks(cut: &[f32], level: f32, side: bool, w: usize, h: usize, limit: f32, area: f32) -> Vec<usize> {
    let mut seen = vec![false; w * h];
    let mut out = vec![];
    for s in 0..w * h {
        if seen[s] || (cut[s] > level) != side {
            continue;
        }
        seen[s] = true;
        let mut q = vec![s];
        let (mut x0, mut x1, mut y1) = (s % w, s % w, s / w);
        let mut k = 0;
        while k < q.len() {
            let i = q[k];
            k += 1;
            let (x, y) = (i % w, i / w);
            (x0, x1, y1) = (x0.min(x), x1.max(x), y1.max(y));
            for (ok, j) in [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)] {
                if ok && !seen[j] && (cut[j] > level) == side {
                    seen[j] = true;
                    q.push(j);
                }
            }
        }
        if (q.len() as f32) < area && (x1 - x0 + 1).max(y1 - s / w + 1) as f32 <= limit {
            out.extend(q);
        }
    }
    out
}

/// 版を、幅 min（画素）より細い線も狭い隙間もない形に直す
fn carvable(b: &mut Block, w: usize, h: usize, min: f32) {
    if min <= 0.0 {
        return;
    }
    let old = b.cut.clone();
    // 点や、かすれて切れた線の名残は、なくす
    let gone = specks(&old, THIN, true, w, h, min * 4.0, min * min * 3.0);
    let mut cut = old.clone();
    for &i in &gone {
        // 縁の薄い画素も一緒に消す
        let (x, y) = (i % w, i / w);
        for v in y.saturating_sub(1)..(y + 2).min(h) {
            for u in x.saturating_sub(1)..(x + 2).min(w) {
                cut[v * w + u] = 0.0;
            }
        }
    }
    // 細い線を太らせる
    let r = min * 0.5;
    let on: Vec<bool> = cut.iter().map(|&c| c > THIN).collect();
    let inside = distance(&on.iter().map(|&o| !o).collect::<Vec<_>>(), w, h);
    let mut seed = core(&on, w, h, r.ceil() as usize + 2);
    seed.par_iter_mut().zip(&inside).for_each(|(s, &d)| *s &= d - 0.5 < r);
    if seed.iter().any(|&s| s) {
        let d = distance(&seed, w, h);
        cut.par_iter_mut().zip(&d).for_each(|(c, &d)| *c = c.max((0.5 + r - d).clamp(0.0, 1.0)));
    }
    // 狭い隙間を埋める
    let near = distance(&cut.iter().map(|&c| c > 0.5).collect::<Vec<_>>(), w, h);
    let open: Vec<bool> = near.iter().map(|&d| d - 0.5 > r).collect();
    if open.iter().any(|&o| o) {
        let d = distance(&open, w, h);
        cut.par_iter_mut().zip(&d).for_each(|(c, &d)| *c = c.max((d - r).clamp(0.0, 1.0)));
    }
    for i in specks(&cut, 0.5, false, w, h, min * 2.0, min * min) {
        cut[i] = 1.0;
    }
    // 広がった所にも、となりと同じ量の絵具を置く
    let had: Vec<f32> = old.iter().map(|&c| (c > 0.5) as u8 as f32).collect();
    let amt: Vec<f32> = had.iter().zip(&b.ink).map(|(&a, &i)| a * i).collect();
    let sg = r.max(1.0);
    let (n, a) = (blur(&had, w, h, sg), blur(&amt, w, h, sg));
    for i in 0..w * h {
        if cut[i] > 0.0 && had[i] == 0.0 && n[i] > 1e-6 {
            b.ink[i] = a[i] / n[i];
        }
    }
    b.cut = cut;
}

/// 彫り残す所の輪郭。画素の単位で、どれも閉じた輪
fn outline(cut: &[f32], w: usize, h: usize) -> Vec<Vec<(f32, f32)>> {
    // 外に 1 画素ずつ空きを足した格子で、値が半分になる所をたどる。格子の辺の番号は、横の辺が 2i、縦の辺が 2i+1
    let gw = w + 2;
    let at = |x: usize, y: usize| if x == 0 || y == 0 || x > w || y > h { 0.0 } else { cut[(y - 1) * w + x - 1] };
    let link: Vec<(usize, usize)> = (0..h + 1)
        .into_par_iter()
        .flat_map_iter(|y| {
            let mut out = vec![];
            for x in 0..w + 1 {
                let c = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
                let k = (0..4).fold(0, |k, i| k | ((c[i] > 0.5) as usize) << i);
                if k == 0 || k == 15 {
                    continue;
                }
                let i = y * gw + x;
                let [t, r, b, l] = [2 * i, 2 * (i + 1) + 1, 2 * (i + gw), 2 * i + 1];
                // 内側を右に見て進む
                let mid = c.iter().sum::<f32>() > 2.0;
                match k {
                    1 => out.push((l, t)),
                    2 => out.push((t, r)),
                    3 => out.push((l, r)),
                    4 => out.push((r, b)),
                    5 if mid => out.extend([(l, b), (r, t)]),
                    5 => out.extend([(l, t), (r, b)]),
                    6 => out.push((t, b)),
                    7 => out.push((l, b)),
                    8 => out.push((b, l)),
                    9 => out.push((b, t)),
                    10 if mid => out.extend([(t, l), (b, r)]),
                    10 => out.extend([(t, r), (b, l)]),
                    11 => out.push((b, r)),
                    12 => out.push((r, l)),
                    13 => out.push((r, t)),
                    _ => out.push((t, l)),
                }
            }
            out
        })
        .collect();
    let point = |e: usize| {
        let (x, y) = (e / 2 % gw, e / 2 / gw);
        let (u, v) = if e % 2 == 0 { (x + 1, y) } else { (x, y + 1) };
        let (a, b) = (at(x, y), at(u, v));
        let t = (0.5 - a) / (b - a);
        // 格子の点 1 が、画素 0 の中心（0.5）
        (lerp(x as f32, u as f32, t) - 0.5, lerp(y as f32, v as f32, t) - 0.5)
    };
    let mut next: HashMap<usize, usize> = link.iter().copied().collect();
    let mut out = vec![];
    for (s, _) in link {
        let mut ring = vec![];
        let mut e = s;
        while let Some(n) = next.remove(&e) {
            ring.push(point(e));
            e = n;
        }
        if ring.len() > 2 {
            out.push(ring);
        }
    }
    out
}

/// 輪の点を、ずれが tol を超えない範囲で減らす
fn thin_out(p: &[(f32, f32)], tol: f32) -> Vec<(f32, f32)> {
    let far = |a: usize| (0..p.len()).max_by(|&i, &j| (p[i].0 - p[a].0).hypot(p[i].1 - p[a].1).total_cmp(&(p[j].0 - p[a].0).hypot(p[j].1 - p[a].1))).unwrap();
    // いちばん離れた 2 点で割る
    let a = far(0);
    let q: Vec<_> = (0..=p.len()).map(|i| p[(a + i) % p.len()]).collect();
    let b = (far(a) + p.len() - a) % p.len();
    let mut keep = vec![false; q.len()];
    (keep[0], keep[b]) = (true, true);
    let mut todo = vec![(0, b), (b, q.len() - 1)];
    while let Some((s, e)) = todo.pop() {
        let (d, l) = ((q[e].0 - q[s].0, q[e].1 - q[s].1), (q[e].0 - q[s].0).hypot(q[e].1 - q[s].1).max(1e-9));
        let gap = |i: usize| {
            let t = (((q[i].0 - q[s].0) * d.0 + (q[i].1 - q[s].1) * d.1) / (l * l)).clamp(0.0, 1.0);
            (q[i].0 - q[s].0 - d.0 * t).hypot(q[i].1 - q[s].1 - d.1 * t)
        };
        if let Some(m) = (s + 1..e).max_by(|&i, &j| gap(i).total_cmp(&gap(j))) {
            if gap(m) > tol {
                keep[m] = true;
                todo.extend([(s, m), (m, e)]);
            }
        }
    }
    (0..q.len() - 1).filter(|&i| keep[i]).map(|i| q[i]).collect()
}

/// 紙の左上を原点とする mm で、見当の台（彫り残す所）と、のみを入れる線。
/// 摺った紙の向きで返すので、鏡映しにすると、かぎが右下に来る。縦長の紙では、版木を右へ 90 度回すと右下に来る
#[allow(clippy::type_complexity)]
fn kento(pw: f32, ph: f32, margin: f32) -> (Vec<Vec<(f32, f32)>>, Vec<Vec<(f32, f32)>>) {
    let long = pw.max(ph);
    // u は長い辺に沿って、かぎからの距離。n は紙の外へ
    let at = |u: f32, n: f32| if pw >= ph { (u, ph + n) } else { (-n, u) };
    let inn = (margin * 0.6).min(8.0);
    let out = FUCHI - 3.0;
    let (a, b) = ((long * 0.08).min(25.0), (long * 0.05).min(15.0));
    let (len, end) = ((long * 0.1).min(30.0), long - (long * 0.12).min(40.0));
    let poly = |p: &[(f32, f32)]| p.iter().map(|&(u, n)| at(u, n)).collect::<Vec<_>>();
    (
        vec![
            poly(&[(-out, out), (a + 5.0, out), (a + 5.0, -inn), (inn, -inn), (inn, -b - 5.0), (-out, -b - 5.0)]),
            poly(&[(end - len - 5.0, out), (end + 5.0, out), (end + 5.0, -inn), (end - len - 5.0, -inn)]),
        ],
        vec![poly(&[(0.0, -b), (0.0, 0.0), (a, 0.0)]), poly(&[(end - len, 0.0), (end, 0.0)])],
    )
}

fn d(rings: &[Vec<(f32, f32)>], close: bool, f: impl Fn((f32, f32)) -> (f32, f32)) -> String {
    let mut s = String::new();
    for r in rings {
        for (k, &p) in r.iter().enumerate() {
            let (x, y) = f(p);
            write!(s, "{}{x:.3} {y:.3}", if k == 0 { "M" } else if k == 1 { "L" } else { " " }).unwrap();
        }
        if close {
            s.push('Z');
        }
    }
    s
}

pub const ENOGU: [&str; 15] = ["墨", "薄墨", "ベロ藍", "本藍", "露草", "紅", "蘇芳", "丹", "朱", "紅殻", "石黄", "鬱金", "藤黄", "黄土", "胡粉"];
const FILE: [&str; N] = ["omohan", "irohan1", "irohan2", "irohan3", "irohan4"];
const LABEL: [&str; N] = ["主版", "色版 1", "色版 2", "色版 3", "色版 4"];

/// 1 つの版の絵具
#[derive(Clone, Copy)]
pub struct Nuri {
    pub kind: u32,
    pub amount: f32,
    pub force: f32,
}

/// 版を彫れる形に直して、版下と手順を書く。blocks は直した版になるので、続けて摺れば試し摺りになる
pub fn write(o: &Horu, v: &View, margin: f32, blocks: &mut [Block], nuri: &[Nuri; N], order: &[usize; N]) -> Result<(), String> {
    let (w, h, ppm) = (v.w, v.h, v.ppm);
    let put = |name: &str, s: &str| {
        let p = format!("{}/{name}", o.dir);
        std::fs::write(&p, s).map_err(|e| format!("{p}: {e}"))
    };
    std::fs::create_dir_all(format!("{}/laser", o.dir)).map_err(|e| format!("{}: {e}", o.dir))?;
    blocks.par_iter_mut().for_each(|b| carvable(b, w, h, o.hoso * ppm));

    let (pw, ph) = (w as f32 / ppm + 2.0 * margin, h as f32 / ppm + 2.0 * margin);
    let (bw, bh) = (pw + 2.0 * FUCHI, ph + 2.0 * FUCHI);
    // 紙の座標 → 板の座標
    let place = |(x, y): (f32, f32)| (if o.kagami { bw - (x + FUCHI) } else { x + FUCHI }, y + FUCHI);
    let (dai, sen) = kento(pw, ph, margin);
    let (dai, sen) = (d(&dai, true, place), d(&sen, false, place));
    let head = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{bw:.3}mm\" height=\"{bh:.3}mm\" viewBox=\"0 0 {bw:.3} {bh:.3}\">\n");
    let line = format!("<path id=\"kento\" fill=\"none\" stroke=\"#f00\" stroke-width=\"0.1\" d=\"{sen}\"/>\n");

    let mut rows = String::new();
    let mut nth = 0;
    for (n, &p) in order.iter().enumerate() {
        let (svg, laser, mihon) = (format!("han{}_{}.svg", n + 1, FILE[p]), format!("laser/han{}_{}.svg", n + 1, FILE[p]), format!("han{}_{}.png", n + 1, FILE[p]));
        let b = &blocks[p];
        let area = b.cut.par_iter().sum::<f32>() / (w * h) as f32;
        if area < 1e-6 || nuri[p].amount <= 0.0 || nuri[p].force <= 0.0 {
            // 前に書き出した、今は使わない版を残さない
            for f in [svg, laser, mihon] {
                let _ = std::fs::remove_file(format!("{}/{f}", o.dir));
            }
            continue;
        }
        nth += 1;
        let rings: Vec<Vec<(f32, f32)>> = outline(&b.cut, w, h).par_iter().map(|r| thin_out(r, 0.015 * ppm)).filter(|r| r.len() > 2).collect();
        let han = d(&rings, true, |(x, y)| place((x / ppm + margin, y / ppm + margin)));
        let title = format!("<title>{}（{}）</title>\n", LABEL[p], ENOGU[nuri[p].kind as usize]);
        put(&svg, &format!("{head}{title}<path id=\"han\" fill-rule=\"evenodd\" d=\"{han}\"/>\n<path id=\"kento-dai\" d=\"{dai}\"/>\n{line}<rect id=\"ita\" x=\"0\" y=\"0\" width=\"{bw:.3}\" height=\"{bh:.3}\" fill=\"none\" stroke=\"#00f\" stroke-width=\"0.1\"/>\n</svg>\n"))?;
        put(&laser, &format!("{head}{title}<path id=\"sarau\" fill-rule=\"evenodd\" d=\"M0 0L{bw:.3} 0 {bw:.3} {bh:.3} 0 {bh:.3}Z{han}{dai}\"/>\n{line}</svg>\n"))?;

        // 1 枚だけを摺った見本
        let ink = pigment(nuri[p].kind, nuri[p].amount).unwrap();
        let mut s = Sheet::new(v, Touch::OFF, margin);
        s.print(v, b, p, &ink, nuri[p].force, Touch::OFF);
        small(&format!("{}/{mihon}", o.dir), &s, ppm)?;

        // 絵具の量が変わる所が目に見えるほどあれば、ぼかし
        let (full, soft) = (0..w * h).filter(|&i| b.cut[i] > 0.9).fold((0usize, 0usize), |(a, s), i| (a + 1, s + (b.ink[i] < 0.9) as usize));
        let boka = soft as f32 / full.max(1) as f32;
        let force = if nuri[p].force < 0.8 { "弱く" } else if nuri[p].force > 1.2 { "強く" } else { "ふつうに" };
        write!(
            rows,
            "<tr><td>{nth}</td><td>{}<br><a href=\"{svg}\">{svg}</a><br><a href=\"{laser}\">{laser}</a></td><td>{}（濃さ {:.2}）を、{force}摺る{}</td><td>{:.0}%</td><td><img src=\"{mihon}\"></td></tr>\n",
            LABEL[p],
            ENOGU[nuri[p].kind as usize],
            nuri[p].amount,
            if boka > 0.02 { "。<br><b>ぼかしあり</b>: 見本で薄い所は、版の上の絵具を拭き取るか、水でのばす" } else { "" },
            area * 100.0
        )
        .unwrap();
    }
    let hoso = if o.hoso > 0.0 { format!("{:.2} mm より細い線は太らせ、それより狭い隙間は埋めました。", o.hoso) } else { "細すぎる線や狭すぎる隙間は、直していません。".into() };
    let muki = if o.kagami { "板に描く向き（鏡映し）です。そのまま板に写して彫れます。" } else { "摺り上がりの向き（鏡映しにしていない）です。板には裏返して貼ってください。" };
    let kagi = if pw >= ph {
        "板の上では、かぎ見当が右下、引きつけ見当が下の辺の左寄りです。"
    } else {
        "縦長の絵なので、長い辺に付けました。板を右へ 90 度回すと、かぎ見当が右下、引きつけ見当が下の辺の左寄りに来ます。"
    };
    put(
        "tejun.html",
        &format!(
            "<!DOCTYPE html>\n<html lang=\"ja\"><meta charset=\"utf-8\"><title>版下と摺りの手順</title>\n<style>body{{font:16px/1.8 serif;max-width:60em;margin:2em auto;padding:0 1em;color:#222;background:#faf6ec}}img{{max-width:100%;border:1px solid #ccc}}td img{{width:16em}}table{{border-collapse:collapse}}td,th{{border:1px solid #bbb;padding:.5em;vertical-align:top}}</style>\n\
<h1>版下と摺りの手順</h1>\n<img src=\"tameshi.png\">\n<p>書き出した版で摺った、試し摺りの絵です。</p>\n\
<h2>大きさ</h2>\n<ul><li>紙: {pw:.1} × {ph:.1} mm</li><li>版木: {bw:.1} × {bh:.1} mm を {nth} 面</li></ul>\n<p>SVG は実寸です。印刷や加工のときは、拡大・縮小を切って（100% で）、紙の幅を物差しで確かめてください。{hoso}</p>\n\
<h2>彫る</h2>\n<ul><li>{muki}</li><li><b>手で彫る</b>: han で始まる SVG の、黒い所を残して、白い所をさらう。青い線は板の端。</li><li><b>レーザーや切削機</b>: laser フォルダの SVG の、黒い所をさらう。白い所が残る。</li>\
<li><b>見当</b>: {kagi}赤い線にのみを垂直に入れ、線の内側（絵の側）だけを、紙の厚みほど浅く斜めにさらう。深くすると紙が落ち込んでずれる。見当の台には絵具を付けない。</li></ul>\n\
<h2>摺る順番</h2>\n<table><tr><th></th><th>版</th><th>絵具</th><th>残す広さ</th><th>1 枚だけ摺った見本</th></tr>\n{rows}</table>\n\
<p>見本で色の付いていない所は、版に残っていても絵具を置きません。</p>
<p>絵具の濃さはこのソフトの中の目安で、実際の絵具の分量ではありません。試し摺りをして、見本に合わせてください。木目・ばれんの跡・版ずれは版には入っていません。</p>\n</html>\n"
        ),
    )
}

/// 見本の絵は、1 mm に 5 画素ほどに縮めて書く
pub fn small(path: &str, s: &Sheet, ppm: f32) -> Result<(), String> {
    let k = (ppm / 5.0).round().max(1.0) as usize;
    let (w, h, lin) = (s.w / k, s.h / k, s.linear());
    let px: Vec<u8> = (0..w * h)
        .into_par_iter()
        .flat_map_iter(|i| {
            let mut c = [0.0f32; 3];
            for j in 0..k * k {
                let q = lin[(i / w * k + j / k) * s.w + i % w * k + j % k];
                for a in 0..3 {
                    c[a] += q[a] / (k * k) as f32;
                }
            }
            c.map(srgb8)
        })
        .collect();
    crate::save(path, w, h, &px, ppm / k as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(w: usize, h: usize, f: impl Fn(f32, f32) -> bool) -> Block {
        // 4×4 点で縁をなめらかにする
        let cut = (0..w * h)
            .map(|i| (0..16).filter(|j| f((i % w) as f32 + (j % 4) as f32 * 0.25 + 0.125, (i / w) as f32 + (j / 4) as f32 * 0.25 + 0.125)).count() as f32 / 16.0)
            .collect();
        Block { cut, ink: vec![1.0; w * h] }
    }
    fn area(p: &[(f32, f32)]) -> f32 {
        (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>() * 0.5
    }

    #[test]
    fn outline_keeps_size_and_holes() {
        let b = block(80, 60, |x, y| {
            let r = (x - 40.0).hypot(y - 30.0);
            r < 20.0 && r > 8.0
        });
        let o: Vec<_> = outline(&b.cut, 80, 60).iter().map(|r| thin_out(r, 0.1)).collect();
        assert_eq!(o.len(), 2);
        let want = std::f32::consts::PI * (400.0 - 64.0);
        let got = o.iter().map(|r| area(r)).sum::<f32>().abs();
        assert!((got - want).abs() < want * 0.02, "{got} {want}");
        // 紙の端まである面は、ちょうど端で閉じる
        let o = outline(&vec![1.0; 12], 4, 3);
        assert!((area(&o[0]).abs() - 12.0).abs() < 0.6, "{:?}", o);
    }

    #[test]
    fn thin_lines_grow_and_narrow_gaps_close() {
        // 幅 2 の線、隙間 2 の 2 枚の板、小さな点、太い板
        let mut b = block(200, 120, |x, y| {
            (y > 10.0 && y < 12.0 && x > 10.0 && x < 190.0)
                || (y > 40.0 && y < 60.0 && x > 20.0 && x < 180.0 && !(x > 99.0 && x < 101.0))
                || (x - 30.0).hypot(y - 90.0) < 1.2
                || (x > 100.0 && x < 150.0 && y > 80.0 && y < 100.0)
        });
        carvable(&mut b, 200, 120, 6.0);
        let col = |x: usize, y0: usize, y1: usize| (y0..y1).map(|y| b.cut[y * 200 + x]).sum::<f32>();
        assert!((col(100, 0, 30) - 6.0).abs() < 1.0, "{}", col(100, 0, 30));
        assert!(b.cut[50 * 200 + 100] > 0.9);
        assert!(b.cut[90 * 200 + 30] < 0.1);
        // もともと太い所は、変わらない
        assert!((col(125, 70, 110) - 20.0).abs() < 0.6, "{}", col(125, 70, 110));
    }

    #[test]
    fn kento_stays_off_the_picture() {
        for (w, h, m) in [(390.0, 260.0, 13.0), (260.0, 390.0, 13.0), (100.0, 100.0, 0.0), (148.0, 100.0, 5.0)] {
            let (dai, sen) = kento(w, h, m);
            for &(x, y) in dai.iter().flatten() {
                assert!(x < m || y < m || x > w - m || y > h - m || m == 0.0 && (x <= 0.0 || y <= 0.0 || x >= w || y >= h));
                assert!(x >= -FUCHI && y >= -FUCHI && x <= w + FUCHI && y <= h + FUCHI);
            }
            // のみの線は、どれも紙の端にある
            assert!(sen.iter().flatten().all(|&(x, y)| x == 0.0 || (y - h).abs() < 1e-3 || y == 0.0));
        }
    }
}
