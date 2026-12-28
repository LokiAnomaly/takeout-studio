use crate::archive::{ArchiveEntry, ZipCache};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// 3-stage parallel BLAKE3 deduplication (byte size → 64 KB prefix → full hash).
/// Returns the indices of extra duplicate copies (keeping the first copy of each unique hash).
/// Shared by both `scanner.rs` and `processor.rs`.
pub fn find_duplicate_indices(media_entries: &[ArchiveEntry]) -> HashSet<usize> {
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (idx, entry) in media_entries.iter().enumerate() {
        if entry.size > 0 {
            by_size.entry(entry.size).or_default().push(idx);
        }
    }

    let size_candidates: Vec<usize> = by_size
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();

    if size_candidates.is_empty() {
        return HashSet::new();
    }

    let prefix_hashes: Vec<(usize, [u8; 32])> = size_candidates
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

    let full_candidates: Vec<usize> = by_prefix
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();

    if full_candidates.is_empty() {
        return HashSet::new();
    }

    let mut full_hashes: Vec<(usize, [u8; 32])> = full_candidates
        .par_iter()
        .map_init(ZipCache::new, |cache, &idx| {
            media_entries[idx].hash_full(cache).map(|h| (idx, h))
        })
        .flatten()
        .collect();

    // Deterministic order so the first occurrence is always preserved
    full_hashes.sort_unstable_by_key(|(idx, _)| *idx);

    let mut seen: HashSet<[u8; 32]> = HashSet::new();
    let mut dup_indices: HashSet<usize> = HashSet::new();

    for (idx, h) in full_hashes {
        if !seen.insert(h) {
            dup_indices.insert(idx);
        }
    }

    dup_indices
}

/// Returns display paths of exact byte-identical duplicate media files (extra copies beyond the first).
/// Works seamlessly across both extracted folders and multiple `.zip` archives.
pub fn find_duplicates_entries(media_entries: &[ArchiveEntry]) -> Vec<String> {
    let mut dup_indices: Vec<usize> = find_duplicate_indices(media_entries).into_iter().collect();
    dup_indices.sort_unstable();
    dup_indices
        .into_iter()
        .map(|idx| media_entries[idx].display_path())
        .collect()
}