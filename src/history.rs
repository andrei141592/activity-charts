use super::*;
use std::collections::VecDeque;
#[derive(Default)]
pub struct History {
    pub samples: VecDeque<(f64, Values)>,
    ranges: [Option<Range>; VALUE_COUNT],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range(pub f64, pub f64);
impl Range {
    pub fn fraction(self, value: f64) -> f64 {
        if self.1 > self.0 {
            ((value - self.0) / (self.1 - self.0)).clamp(0., 1.)
        } else if self.0 == 0. {
            0.
        } else {
            0.5
        }
    }
    pub fn include(&mut self, value: f64) {
        self.0 = self.0.min(value);
        self.1 = self.1.max(value);
    }
}
pub struct Plot {
    pub ranges: [Option<Range>; VALUE_COUNT],
    pub cols: Vec<Values>,
    pub start: f64,
    pub energy: [Num; 3],
}
impl History {
    pub fn append(&mut self, t: f64, v: Values) {
        // Keep raw extrema independent of bucket averaging and history eviction.
        for i in [5, 6, 12, 18] {
            if let Some(x) = v[i].filter(|x| x.is_finite()) {
                self.ranges[i].get_or_insert(Range(x, x)).include(x);
            }
        }
        if self.samples.len() == 3601 {
            self.samples.pop_front();
        }
        self.samples.push_back((t, v));
    }
    pub fn plot(&self, w: usize, sec: usize) -> Plot {
        let h = &self.samples;
        let &(end, live) = h.back().unwrap();
        let mut cols = vec![[None; VALUE_COUNT]; w];
        let slot = |t: f64| (t * w as f64 / sec as f64).floor() as i64;
        let first = slot(end) - w as i64 + 1;
        // Render fixed clock buckets, but integrate the exact requested time span.
        // Partial columns at either edge must not change totals on resize.
        let start = h[0].0.max(end - sec as f64);
        let mut counts = vec![[0u16; VALUE_COUNT]; w];
        let mut next = w;
        for &(t, v) in h.iter().rev() {
            let j = slot(t) - first;
            if w > sec {
                let stop = next.min((slot(t + 1.) - first).max(0) as usize);
                for col in cols.iter_mut().take(stop).skip((j + 1).max(0) as usize) {
                    *col = v
                }
            }
            if j < 0 {
                break;
            }
            next = j as usize;
            for (i, x) in v.iter().enumerate() {
                if let Some(x) = x {
                    *cols[next][i].get_or_insert(0.) += x;
                    counts[next][i] += 1;
                }
            }
        }
        for (col, count) in cols.iter_mut().zip(counts) {
            for (v, n) in col.iter_mut().zip(count) {
                if n > 1 {
                    *v = Some(v.unwrap() / n as f64)
                }
            }
        }
        let mut energy = std::array::from_fn(|i| live[i + 12].map(|_| 0.));
        for i in (1..h.len()).rev() {
            let dt = h[i].0 - start.max(h[i - 1].0);
            if dt <= 0. {
                break;
            }
            for (j, e) in energy.iter_mut().enumerate() {
                if let Some(v) = h[i].1[j + 12] {
                    *e.get_or_insert(0.) += v * dt / 3600.
                }
            }
        }
        Plot {
            ranges: self.ranges,
            cols,
            start,
            energy,
        }
    }
}
#[test]
fn clipping() {
    let mut h = History::default();
    for t in 0..=120 {
        let mut v = [None; VALUE_COUNT];
        v[12] = Some(3600.);
        h.append(t as f64, v)
    }
    for width in [24, 60, 120, 150, 240] {
        assert_eq!(h.plot(width, 120).energy, [Some(120.), None, None]);
        h.append(120.5, [Some(3600.); VALUE_COUNT]);
        assert_eq!(h.plot(width, 120).start, 0.5);
        assert_eq!(h.plot(width, 120).energy[0], Some(120.));
        h.samples.pop_back();
    }
}

#[test]
fn session_ranges_outlive_zoom_eviction_and_history_reset() {
    let mut h = History::default();
    for t in 0..3605 {
        let mut v = [None; VALUE_COUNT];
        for i in [5, 6, 12, 18] {
            v[i] = Some(
                i as f64
                    + match t {
                        0 => 2.,
                        1 => 91.,
                        _ => 40.,
                    },
            );
        }
        h.append(t as f64, v);
    }
    for sec in [120, 3600] {
        let p = h.plot(44, sec);
        for i in [5, 6, 12, 18] {
            assert_eq!(p.ranges[i], Some(Range(i as f64 + 2., i as f64 + 91.)));
        }
        assert!(p.cols.iter().all(|c| c[12] == Some(52.)));
    }
    h.samples.clear();
    h.append(4000., [None; VALUE_COUNT]);
    assert_eq!(h.plot(44, 120).ranges[12], Some(Range(14., 103.)));
    assert_eq!(History::default().ranges[12], None);
}
