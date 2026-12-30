use crate::archive::{ArchiveEntry, ZipCache};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Same as `find_duplicate_groups`, but groups I/O by `source_id` (opening each ZIP once)
/// and invokes `on_progress(done, total)` during hashing stages.
pub fn find_duplicate_groups_with_progress<F>(
    media_entries: &[ArchiveEntry],
    on_progress: F,
) -> Vec<Vec<usize>>
where
    F: Fn(u64, u64) + Sync,
{
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (idx, entry) in media_entries.iter().enumerate() {
        if entry.size > 0 {
            by_size.entry(entry.size).or_default().push(idx);
        }
    }

    let mut direct_full_candidates: Vec<usize> = Vec::new();
    let mut prefix_stage_candidates: Vec<usize> = Vec::new();
    let mut precomputed_pairs: Vec<(usize, [u8; 32])> = Vec::new();

    for group in by_size.into_values() {
        if group.len() < 2 {
            continue;
        }
        let has_precomputed = group
            .iter()
            .any(|&idx| media_entries[idx].precomputed_hash.is_some());

        if has_precomputed {
            for idx in group {
                if let Some(h) = media_entries[idx].precomputed_hash {
                    precomputed_pairs.push((idx, h));
                } else {
                    direct_full_candidates.push(idx);
                }
            }
        } else {
            prefix_stage_candidates.extend(group);
        }
    }

    // 64 KB prefix stage grouped by source_id so each ZIP central directory is opened ONCE
    if !prefix_stage_candidates.is_empty() {
        let total = prefix_stage_candidates.len() as u64;
        let done = AtomicU64::new(0);
        on_progress(0, total);

        let mut by_source: HashMap<usize, Vec<usize>> = HashMap::new();
        for idx in prefix_stage_candidates {
            by_source
                .entry(media_entries[idx].source_id)
                .or_default()
                .push(idx);
        }
        let source_batches: Vec<Vec<usize>> = by_source.into_values().collect();

        let prefix_hashes: Vec<(usize, [u8; 32])> = source_batches
            .into_par_iter()
            .flat_map_iter(|batch| {
                let mut cache = ZipCache::new();
                let mut out = Vec::with_capacity(batch.len());
                for idx in batch {
                    if let Ok(buf) = media_entries[idx].read_prefix(65_536, &mut cache) {
                        out.push((idx, *blake3::hash(&buf).as_bytes()));
                    }
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if d.is_multiple_of(250) || d == total {
                        on_progress(d, total);
                    }
                }
                out
            })
            .collect();

        let mut by_prefix: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
        for (idx, h) in prefix_hashes {
            by_prefix.entry(h).or_default().push(idx);
        }

        for group in by_prefix.into_values() {
            if group.len() > 1 {
                direct_full_candidates.extend(group);
            }
        }
    }

    let mut all_hashes: Vec<(usize, [u8; 32])> = precomputed_pairs;
    if !direct_full_candidates.is_empty() {
        let total = direct_full_candidates.len() as u64;
        let done = AtomicU64::new(0);
        on_progress(0, total);

        let mut by_source: HashMap<usize, Vec<usize>> = HashMap::new();
        for idx in direct_full_candidates {
            by_source
                .entry(media_entries[idx].source_id)
                .or_default()
                .push(idx);
        }
        let source_batches: Vec<Vec<usize>> = by_source.into_values().collect();

        let computed: Vec<(usize, [u8; 32])> = source_batches
            .into_par_iter()
            .flat_map_iter(|batch| {
                let mut cache = ZipCache::new();
                let mut out = Vec::with_capacity(batch.len());
                for idx in batch {
                    if let Some(h) = media_entries[idx].hash_full(&mut cache) {
                        out.push((idx, h));
                    }
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if d.is_multiple_of(100) || d == total {
                        on_progress(d, total);
                    }
                }
                out
            })
            .collect();
        all_hashes.extend(computed);
    }

    let mut by_full: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
    for (idx, h) in all_hashes {
        by_full.entry(h).or_default().push(idx);
    }

    let mut groups: Vec<Vec<usize>> = by_full
        .into_values()
        .filter(|g| g.len() > 1)
        .map(|mut g| {
            g.sort_unstable();
            g
        })
        .collect();
    groups.sort_unstable_by_key(|g| g[0]);
    groups
}

pub fn find_duplicates_entries_with_progress<F>(
    media_entries: &[ArchiveEntry],
    on_progress: F,
) -> Vec<String>
where
    F: Fn(u64, u64) + Sync,
{
    let mut dup_indices: Vec<usize> =
        find_duplicate_groups_with_progress(media_entries, on_progress)
            .into_iter()
            .flat_map(|g| g.into_iter().skip(1))
            .collect();
    dup_indices.sort_unstable();
    dup_indices
        .into_iter()
        .map(|idx| media_entries[idx].display_path())
        .collect()
}
