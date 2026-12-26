//! hanga — 3D の場面を版に彫り、和紙に摺る。
//! 画素に色を塗らない。絵は必ず「版」と「摺り」だけで作る。

mod blender;
mod carve;
mod enkin;
mod fude;
mod haishoku;
mod hanshita;
mod horisen;
mod hoso;
mod ink;
mod kage;
mod kasumi;
mod math;
mod scene;
mod suri;
mod view;

use carve::*;
use ink::*;
use rayon::prelude::*;
use std::time::Instant;
use suri::*;

fn recipes() -> Vec<Recipe> {
    let std = [KEY, KI, USU, BENI, KOI];
    vec![
        Recipe { name: "yuu", ink: [Some(sumi()), Some(ai(0.62)), Some(beni(0.95)), Some(oudo(0.85)), Some(ai(2.1))], order: std },
        // 色版を逆の順に（濃い色から）
        Recipe { name: "gyaku", ink: [Some(sumi()), Some(ai(0.62)), Some(beni(0.95)), Some(oudo(0.85)), Some(ai(2.1))], order: [KOI, BENI, USU, KI, KEY] },
        // 藍摺り: 同じ版を、藍の濃淡だけで
        Recipe { name: "aizuri", ink: [Some(ai(4.5)), Some(ai(0.55)), Some(ai(0.22)), Some(ai(0.28)), Some(ai(2.1))], order: std },
        // 夜: 紅をやめ、最後に薄墨を紅の版で重ねる
        Recipe { name: "yoru", ink: [Some(sumi()), Some(ai(1.5)), Some(usuzumi(1.5)), Some(oudo(0.7)), Some(ai(3.4))], order: [KEY, KI, USU, KOI, BENI] },
    ]
}

pub fn save(path: &str, w: usize, h: usize, rgb: &[u8], ppm: f32) -> Result<(), String> {
    let f = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?);
    let mut e = png::Encoder::new(f, w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    let d = (ppm * 1000.0) as u32;
    e.set_pixel_dims(Some(png::PixelDimensions { xppu: d, yppu: d, unit: png::Unit::Meter }));
    e.write_header().and_then(|mut w| w.write_image_data(rgb)).map_err(|e| format!("{path}: {e}"))
}

pub fn save_blocks(dir: &str, v: &view::View, blocks: &[Block]) -> Result<(), String> {
    let ppm = v.ppm;
    blocks.par_iter().enumerate().try_for_each(|(p, b)| {
        let img: Vec<u8> = (0..v.w * v.h)
            .flat_map(|i| {
                let c = b.cut[i] * (0.25 + 0.75 * b.ink[i]);
                [0.86, 0.72, 0.52].map(|wood: f32| srgb8(wood * (1.0 - c) + 0.02 * c))
            })
            .collect();
        save(&format!("{dir}/han_{p}.png"), v.w, v.h, &img, ppm)?;
        let area = b.cut.iter().sum::<f32>() / (v.w * v.h) as f32;
        println!("  {} 版: 彫り残し {:.1}%", NAMES[p], area * 100.0);
        Ok(())
    })
}

fn iromihon(path: &str) -> Result<(), String> {
    let force = [0.25, 0.5, 1.0, 1.5, 2.0];
    let (cw, ch, ppm) = (34.0f32, 15.0f32, 7.0f32);
    let kinds = 15;
    let v = view::View::blank(cw * force.len() as f32, ch * kinds as f32, ppm);
    let mut s = Sheet::new(&v, Touch::ON, 8.0);
    for k in 0..kinds {
        for (j, &f) in force.iter().enumerate() {
            let cut: Vec<f32> = (0..v.w * v.h)
                .map(|i| {
                    let (x, y) = ((i % v.w) as f32 / ppm - cw * j as f32, (i / v.w) as f32 / ppm - ch * k as f32);
                    (x > 1.5 && x < cw - 1.5 && y > 1.2 && y < ch - 1.2) as u8 as f32
                })
                .collect();
            let b = Block { ink: vec![1.0; cut.len()], cut };
            s.print(&v, &b, 1 + k % 4, &pigment(k as u32, 1.0).unwrap(), f, Touch::ON);
        }
    }
    save(path, s.w, s.h, &s.rgb8(), ppm)
}

fn main() {
    // hanga render <場面> <出力> [版を書き出すフォルダ]: Blender のアドオンから使う
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).is_some_and(|s| s == "render") {
        if let Err(e) = blender::run(&a[2], &a[3], a.get(4).map(|s| s.as_str()), None) {
            eprintln!("エラー: {e}");
            std::process::exit(1);
        }
        return;
    }
    // hanga horu <場面> <出力> <フォルダ> <いちばん細い線 mm> <鏡映し 0・1>: 版下を書き出し、その版で摺る
    if a.get(1).is_some_and(|s| s == "horu") && a.len() == 7 {
        let o = hanshita::Horu { dir: a[4].clone(), hoso: a[5].parse().unwrap_or(0.3), kagami: a[6] != "0" };
        if let Err(e) = blender::run(&a[2], &a[3], None, Some(&o)) {
            eprintln!("エラー: {e}");
            std::process::exit(1);
        }
        return;
    }
    // hanga serve: Blender のプレビューから使う
    if a.get(1).is_some_and(|s| s == "serve") {
        blender::serve();
        return;
    }
    // hanga iromihon <出力.png>: 絵具（縦）と摺る力（横 0.25・0.5・1・1.5・2）の色見本
    if a.get(1).is_some_and(|s| s == "iromihon") {
        iromihon(&a[2]).unwrap();
        return;
    }
    let dir = std::env::args().nth(1).unwrap_or("out".into());
    let ppm: f32 = std::env::args().nth(2).map_or(8.0, |s| s.parse().expect("2 つめは 1 mm あたりの画素数"));
    let power: f32 = std::env::args().nth(3).map_or(1.0, |s| s.parse().expect("3 つめは線の抑揚の強さ"));
    std::fs::create_dir_all(&dir).unwrap();
    let t0 = Instant::now();

    let sc = scene::Scene::build();
    let mut v = view::View::new(&sc, 366.0, 240.0, ppm); // 大判横（約 39 × 26 cm）の絵の部分
    let merged = v.merge_small(0.6);
    println!("見る: 三角形 {}、まとめた小さな面 {}、{:.2} 秒", sc.tris.len(), merged, t0.elapsed().as_secs_f32());

    let t = Instant::now();
    let blocks = carve(&Sample::new(&sc, &v), &sc.strokes, &v, true, power);
    println!("彫る: {:.2} 秒", t.elapsed().as_secs_f32());
    save_blocks(&dir, &v, &blocks).unwrap();
    recipes().par_iter().for_each(|r| {
        for (suffix, touch) in [("", Touch::ON), ("_plain", Touch::OFF)] {
            let t = Instant::now();
            let mut s = Sheet::new(&v, touch, MARGIN);
            s.hajiki = 0.9 * power.min(1.0);
            for (n, &p) in r.order.iter().enumerate() {
                if let Some(ink) = &r.ink[p] {
                    s.print(&v, &blocks[p], p, ink, 1.0, touch);
                }
                if r.name == "yuu" && suffix.is_empty() {
                    save(&format!("{dir}/suri_{}.png", n + 1), s.w, s.h, &s.rgb8(), ppm).unwrap();
                }
            }
            save(&format!("{dir}/{}{suffix}.png", r.name), s.w, s.h, &s.rgb8(), ppm).unwrap();
            println!("摺る: {}{suffix} {:.2} 秒", r.name, t.elapsed().as_secs_f32());
        }
    });
    println!("合計 {:.2} 秒", t0.elapsed().as_secs_f32());
}
