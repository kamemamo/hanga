//! 細い物: 両側に輪郭を彫ると潰れてしまう物（障子の桟、細い枝、竿）を見つけ、それ自体を墨の線 1 本にする。

use rayon::prelude::*;

/// 物ごとの画素の地図 obj（空は u32::MAX）から、太さが k 画素より細く、長く伸びた所を選ぶ。inv は大きいほど手前
pub fn thin(obj: &[u32], inv: &[f32], w: usize, h: usize, k: u32, min_len: f32) -> Vec<bool> {
    // その画素を右下の角とする、いちばん大きな正方形（k で打ち切り）
    let mut s = vec![0u32; w * h];
    for i in 0..w * h {
        let (x, y) = (i % w, i / w);
        let o = obj[i];
        if o == u32::MAX {
            continue;
        }
        // 絵の外へも続いているとみなす
        let l = if x == 0 { k } else if obj[i - 1] == o { s[i - 1] } else { 0 };
        let u = if y == 0 { k } else if obj[i - w] == o { s[i - w] } else { 0 };
        let d = if x == 0 || y == 0 { k } else if obj[i - w - 1] == o { s[i - w - 1] } else { 0 };
        s[i] = (1 + l.min(u).min(d)).min(k);
    }
    // k × k の正方形のどれかに入る画素は、太い
    let mut c: Vec<u32> = s.iter().map(|&s| if s >= k { k } else { 0 }).collect();
    for i in (0..w * h).rev() {
        let (x, y) = (i % w, i / w);
        let mut m = c[i];
        if x + 1 < w {
            m = m.max(c[i + 1].saturating_sub(1));
        }
        if y + 1 < h {
            m = m.max(c[i + w].saturating_sub(1));
            if x + 1 < w {
                m = m.max(c[i + w + 1].saturating_sub(1));
            }
        }
        c[i] = m;
    }
    let mut out: Vec<bool> = (0..w * h).into_par_iter().map(|i| obj[i] != u32::MAX && c[i] == 0).collect();
    // 角の先や小石のような、短いかたまりは除く
    let mut seen = vec![false; w * h];
    let mut comp = vec![];
    let mut short: Vec<Vec<usize>> = vec![];
    for a in 0..w * h {
        if !out[a] || seen[a] {
            continue;
        }
        comp.clear();
        comp.push(a);
        seen[a] = true;
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        // 縁のうち、手前の物に隠れている所の数
        let (mut rim, mut hidden) = (0, 0);
        let mut j = 0;
        while j < comp.len() {
            let i = comp[j];
            j += 1;
            let (x, y) = (i % w, i / w);
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let n = ny * w + nx;
                    if obj[n] != obj[a] {
                        rim += 1;
                        hidden += (inv[n] > inv[i] * 1.002) as usize;
                    }
                    if out[n] && !seen[n] && obj[n] == obj[a] {
                        seen[n] = true;
                        comp.push(n);
                    }
                }
            }
        }
        let len2 = ((x1 - x0 + 1).pow(2) + (y1 - y0 + 1).pow(2)) as f32;
        // 手前の物の陰からのぞく切れ端も、細い物ではない
        if hidden * 3 > rim || len2 < min_len * min_len || len2 < 6.0 * comp.len() as f32 {
            for &i in &comp {
                out[i] = false;
            }
            if hidden * 3 <= rim && len2 >= 2.5 * comp.len() as f32 {
                short.push(comp.clone());
            }
        }
    }
    // 柱に切られた桟のように、短くても、線にした物につながっていれば同じ線にする
    for c in short {
        let joins = c.iter().any(|&i| {
            let (x, y) = (i % w, i / w);
            (x > 0 && out[i - 1]) || (x + 1 < w && out[i + 1]) || (y > 0 && out[i - w]) || (y + 1 < h && out[i + w])
        });
        if joins {
            for i in c {
                out[i] = true;
            }
        }
    }
    out
}

/// 細い物の画素の持ち主を、隣の太い物に譲る。色版は、細い物がないものとして彫る
pub fn give_way(thin: &[bool], a: &mut [u32], w: usize, h: usize) {
    let mut done: Vec<bool> = thin.iter().map(|t| !t).collect();
    let mut edge: Vec<usize> = (0..w * h).filter(|&i| thin[i]).collect();
    while !edge.is_empty() {
        let next: Vec<(usize, u32)> = edge
            .iter()
            .filter_map(|&i| {
                let (x, y) = (i % w, i / w);
                [(x > 0, i.wrapping_sub(1)), (x + 1 < w, i + 1), (y > 0, i.wrapping_sub(w)), (y + 1 < h, i + w)]
                    .into_iter()
                    .find(|&(ok, j)| ok && done[j])
                    .map(|(_, j)| (i, a[j]))
            })
            .collect();
        if next.is_empty() {
            return;
        }
        for &(i, v) in &next {
            a[i] = v;
            done[i] = true;
        }
        edge.retain(|&i| !done[i]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bars_are_thin_but_posts_corners_and_pebbles_are_not() {
        let (w, h) = (100, 100);
        let mut o = vec![0u32; w * h];
        let mut put = |x0: usize, x1: usize, y0: usize, y1: usize, id: u32| (y0..y1).for_each(|y| (x0..x1).for_each(|x| o[y * w + x] = id));
        put(20, 23, 0, 100, 1); // 桟（太さ 3）
        put(0, 100, 50, 53, 2); // 横の桟。交わる所は 2 が手前
        put(60, 72, 0, 40, 3); // 柱
        put(80, 83, 80, 83, 4); // 小石
        let inv: Vec<f32> = o.iter().map(|&o| 1.0 + o as f32).collect();
        let t = thin(&o, &inv, w, h, 6, 15.0);
        for y in 0..h {
            assert!(t[y * w + 21], "桟が途切れる: {y}");
        }
        assert!(t[51 * w + 90] && !t[20 * w + 66] && !t[w + 60] && !t[81 * w + 81] && !t[10 * w + 10]);
        // 奥にあって、手前の物の間からのぞくだけなら、細い物ではない
        let far: Vec<f32> = o.iter().map(|&o| if o == 1 { 0.5 } else { 1.0 }).collect();
        assert!(!thin(&o, &far, w, h, 6, 15.0)[10 * w + 21]);
        let mut a = o.clone();
        give_way(&t, &mut a, w, h);
        assert_eq!((a[10 * w + 21], a[51 * w + 21], a[20 * w + 66]), (0, 0, 3));
    }
}
