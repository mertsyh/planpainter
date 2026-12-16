//! Scoring a segmentation against testkit ground-truth labels
//! (outside 0, wall 1, rooms 2.., ignore 65535).

use crate::Segmentation;

pub const IGNORE: u16 = u16::MAX;
pub const FIRST_ROOM: u16 = 2;

#[derive(Clone, Debug, serde::Serialize)]
pub struct RoomScore {
    pub truth_label: u16,
    /// Detected room (top-level region, children merged) with the largest overlap.
    pub matched: Option<u32>,
    pub iou: f64,
    /// Share of the matched region's pixels that belong to other rooms (merge/leak).
    pub foreign_share: f64,
    /// Detected rooms covering more than 1% of this room.
    pub fragments: usize,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Score {
    pub rooms: Vec<RoomScore>,
    pub mean_iou: f64,
    pub min_iou: f64,
    /// Truth rooms touched (>5% of their area) by a detection that also covers >5% of
    /// another truth room — evaluated over every detection, not just best matches.
    pub merged_rooms: usize,
    /// Detections covering >5% of two or more truth rooms.
    pub merging_detections: usize,
    /// Detected room pixels on truth outside or wall (excluding ignore).
    pub spill_px: u64,
    pub detected_rooms: usize,
}

pub fn score(seg: &Segmentation, truth: &[u16]) -> Score {
    let rooms = seg.rooms();
    let room_index = |id: u32| rooms.iter().position(|&r| r == id);
    let n_truth = truth
        .iter()
        .filter(|&&l| l >= FIRST_ROOM && l != IGNORE)
        .copied()
        .max()
        .map_or(0, |m| (m - FIRST_ROOM + 1) as usize);
    // overlap[t][d]: pixels of truth room t in detected room d (excluding ignore).
    let mut overlap = vec![vec![0u64; rooms.len()]; n_truth];
    let mut truth_area = vec![0u64; n_truth];
    let mut det_area = vec![0u64; rooms.len()];
    let mut spill = 0u64;
    for (i, &t) in truth.iter().enumerate() {
        if t == IGNORE {
            continue;
        }
        let d = match seg.labels[i] {
            0 => None,
            l => room_index(seg.root(l)),
        };
        if t >= FIRST_ROOM {
            truth_area[(t - FIRST_ROOM) as usize] += 1;
        }
        if let Some(d) = d {
            det_area[d] += 1;
            if t >= FIRST_ROOM {
                overlap[(t - FIRST_ROOM) as usize][d] += 1;
            } else {
                spill += 1;
            }
        }
    }
    let mut scores = Vec::new();
    for t in 0..n_truth {
        let best = (0..rooms.len()).max_by_key(|&d| (overlap[t][d], std::cmp::Reverse(d)));
        let s = match best.filter(|&d| overlap[t][d] > 0) {
            Some(d) => {
                let inter = overlap[t][d] as f64;
                let iou = inter / (truth_area[t] + det_area[d] - overlap[t][d]) as f64;
                let other: u64 = (0..n_truth)
                    .filter(|&o| o != t)
                    .map(|o| overlap[o][d])
                    .sum();
                RoomScore {
                    truth_label: FIRST_ROOM + t as u16,
                    matched: Some(rooms[d]),
                    iou,
                    foreign_share: other as f64 / det_area[d].max(1) as f64,
                    fragments: (0..rooms.len())
                        .filter(|&e| overlap[t][e] as f64 > 0.01 * truth_area[t] as f64)
                        .count(),
                }
            }
            None => RoomScore {
                truth_label: FIRST_ROOM + t as u16,
                matched: None,
                iou: 0.0,
                foreign_share: 0.0,
                fragments: 0,
            },
        };
        scores.push(s);
    }
    // Merge/leak over every detection, independent of best-match selection.
    let big = |t: usize, d: usize| overlap[t][d] as f64 > 0.05 * truth_area[t] as f64;
    let mut merged_flag = vec![false; n_truth];
    let mut merging_detections = 0;
    for d in 0..rooms.len() {
        let touched: Vec<usize> = (0..n_truth).filter(|&t| big(t, d)).collect();
        if touched.len() >= 2 {
            merging_detections += 1;
            for t in touched {
                merged_flag[t] = true;
            }
        }
    }
    let merged = merged_flag.iter().filter(|&&f| f).count();
    let ious: Vec<f64> = scores.iter().map(|s| s.iou).collect();
    Score {
        mean_iou: ious.iter().sum::<f64>() / ious.len().max(1) as f64,
        min_iou: ious.iter().cloned().fold(f64::INFINITY, f64::min),
        merged_rooms: merged,
        merging_detections,
        spill_px: spill,
        detected_rooms: rooms.len(),
        rooms: scores,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Region, Segmentation};

    /// Two rooms each keep 94% in their own detection; a third detection joins the
    /// remaining 6% of both. The leak must be reported.
    #[test]
    fn leak_outside_best_matches_is_reported() {
        // 1×100 strip: room A = 0..50, room B = 50..100.
        let truth: Vec<u16> = (0..100).map(|i| if i < 50 { 2 } else { 3 }).collect();
        let labels: Vec<u32> = (0..100)
            .map(|i| {
                if (47..53).contains(&i) {
                    3
                } else if i < 50 {
                    1
                } else {
                    2
                }
            })
            .collect();
        let region = |id| Region {
            id,
            area: 0,
            bbox: [0, 0, 1, 1],
            touches_border: false,
            kept: true,
            parent: None,
        };
        let seg = Segmentation {
            width: 100,
            height: 1,
            labels,
            regions: vec![region(1), region(2), region(3)],
        };
        let s = score(&seg, &truth);
        assert_eq!(s.merging_detections, 1);
        assert_eq!(s.merged_rooms, 2);
        assert!(s.rooms.iter().all(|r| r.iou > 0.9));
    }
}
