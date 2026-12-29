use crate::archive::{ArchiveEntry, ZipCache};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// Computes exact byte-identical groups across folders, `.zip`, and `.tgz` archives.
/// Reuses `precomputed_hash` on `.tgz` entries and runs size -> 64 KB prefix -> full BLAKE3
/// for Disk/ZIP entries. Returns groups containing >= 2 matching indices (sorted ascending).
pub fn find_duplicate_groups(media_entries: &[ArchiveEntry]) -> Vec<Vec<usize>> {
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

    // 64 KB prefix stage for pure Disk/ZIP size collisions
    if !prefix_stage_candidates.is_empty() {
        let prefix_hashes: Vec<(usize, [u8; 32])> = prefix_stage_candidates
            .par_iter()
            .map_init(ZipCache::new, |cache, &idx| {
                media_entries[idx]
                    .read_prefix(65_536, cache)
                    .ok()
                    .map(|buf| (idx, *blake3::hash(&buf).as_bytes()))
            })
            .flatten()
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
        let computed: Vec<(usize, [u8; 32])> = direct_full_candidates
            .par_iter()
            .map_init(ZipCache::new, |cache, &idx| {
                media_entries[idx].hash_full(cache).map(|h| (idx, h))
            })
            .flatten()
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

/// Returns the indices of extra duplicate copies (preserving the first occurrence).
pub fn find_duplicate_indices(media_entries: &[ArchiveEntry]) -> HashSet<usize> {
    let mut dup_indices = HashSet::new();
    for group in find_duplicate_groups(media_entries) {
        for idx in group.into_iter().skip(1) {
            dup_indices.insert(idx);
        }
    }
    dup_indices
}

/// Returns display paths of exact byte-identical duplicate media files (extra copies beyond the first).
pub fn find_duplicates_entries(media_entries: &[ArchiveEntry]) -> Vec<String> {
    let mut dup_indices: Vec<usize> = find_duplicate_indices(media_entries).into_iter().collect();
    dup_indices.sort_unstable();
    dup_indices
        .into_iter()
        .map(|idx| media_entries[idx].display_path())
        .collect()
}
