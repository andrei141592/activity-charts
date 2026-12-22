use std::collections::HashMap;
use std::fmt::Write;
#[derive(Default)]
pub struct Tiles {
    cell: (usize, usize),
    cache: HashMap<u8, Vec<[Vec<u8>; 2]>>,
}
fn tile(mask: u8, w: usize, h: usize) -> Vec<[Vec<u8>; 2]> {
    let mut bands = vec![[vec![0; w], vec![0; w]]; h.div_ceil(6)];
    let size = ((w + 1) / 4).min(h / 8).max(1) as i32;
    for (side, bits) in [[1, 2, 4, 64], [8, 16, 32, 128]].into_iter().enumerate() {
        let x = ((w * (1 + 2 * side)) as i32 - 2 * size).div_euclid(4);
        for (i, bit) in bits.into_iter().enumerate() {
            if mask & bit == 0 {
                continue;
            }
            let y = ((h * (1 + 2 * i)) as i32 - 4 * size).div_euclid(8);
            for dy in -1..=size {
                for dx in -1..=size {
                    let px = (x + dx) as usize;
                    let py = (y + dy) as usize;
                    let inside =
                        (0..size).contains(&dx) as usize + (0..size).contains(&dy) as usize;
                    if inside != 0 && px < w && py < h {
                        bands[py / 6][inside - 1][px] |= 1 << (py % 6)
                    }
                }
            }
        }
    }
    bands
}
impl Tiles {
    pub fn trace(
        &mut self,
        line: &mut String,
        masks: &[u8],
        cell: (usize, usize),
        color: u32,
        row: usize,
    ) {
        let Some(start) = masks.iter().position(|&x| x != 0) else {
            return;
        };
        let end = masks.iter().rposition(|&x| x != 0).unwrap() + 1;
        if cell != self.cell {
            self.cache.clear();
            self.cell = cell
        }
        let (w, h) = cell;
        for &m in &masks[start..end] {
            self.cache.entry(m).or_insert_with(|| tile(m, w, h));
        }
        let tiles: Vec<_> = masks[start..end].iter().map(|m| &self.cache[m]).collect();
        let [r, g, b] = [color >> 16, color >> 8 & 255, color & 255];
        let o = if 299 * r + 587 * g + 114 * b >= 128000 {
            4
        } else {
            98
        };
        let [r, g, b] = [r, g, b].map(|x| (x * 100 + 127) / 255);
        write!(
            line,
            "\x1b[{row};{}H\x1bP0;1q\"1;1;{};{h}#1;2;{o};{o};{o}#2;2;{r};{g};{b}",
            11 + start,
            (end - start) * w
        )
        .unwrap();
        for i in 0..h.div_ceil(6) {
            if i > 0 {
                line.push('-')
            }
            let mut previous = false;
            for j in 0..2 {
                let mut blanks = 0;
                let mut written = false;
                for t in &tiles {
                    for &v in &t[i][j] {
                        if v == 0 {
                            blanks += 1;
                            continue;
                        }
                        if !written {
                            if previous {
                                line.push('$')
                            }
                            line.push_str(if j == 0 { "#1" } else { "#2" });
                            written = true;
                            previous = true
                        }
                        if blanks >= 5 {
                            write!(line, "!{blanks}?").unwrap()
                        } else {
                            line.extend(std::iter::repeat_n('?', blanks))
                        }
                        blanks = 0;
                        line.push((v + 63) as char)
                    }
                }
            }
        }
        while line.ends_with('-') {
            line.pop();
        }
        line.push_str("\x1b\\");
    }
}
