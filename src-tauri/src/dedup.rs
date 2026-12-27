use crate::archive::{ArchiveEntry, ZipCache};
use rayon::prelude::*;
use std::collections::HashMap;

/// Returns display paths of exact byte-identical duplicate media files (extra copies beyond the first).
/// Works seamlessly across both extracted folders and multiple `.zip` archives.
pub fn find_duplicates_entries(media_entries: &[ArchiveEntry]) -> Vec<String> {
    let mut by_size: HashMap<u64, Vec<&ArchiveEntry>> = HashMap::new();
    for entry in media_entries {
        if entry.size > 0 {
            by_size.entry(entry.size).or_default().push(entry);
        }
    }

    let size_candidates: Vec<&ArchiveEntry> = by_size
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();

    if size_candidates.is_empty() {
        return Vec::new();
    }

    let prefix_hashes: Vec<(&ArchiveEntry, [u8; 32])> = size_candidates
        .par_iter()
        .map_init(ZipCache::new, |cache, entry| {
            entry
                .read_prefix(65_536, cache)
                .ok()
                .map(|buf| (*entry, *blake3::hash(&buf).as_bytes()))
        })
        .flatten()
        .collect();

    let mut by_prefix: HashMap<[u8; 32], Vec<&ArchiveEntry>> = HashMap::new();
    for (entry, h) in prefix_hashes {
        by_prefix.entry(h).or_default().push(entry);
    }

    let full_candidates: Vec<&ArchiveEntry> = by_prefix
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();

    if full_candidates.is_empty() {
        return Vec::new();
    }

    let full_hashes: Vec<(&ArchiveEntry, [u8; 32])> = full_candidates
        .par_iter()
        .map_init(ZipCache::new, |cache, entry| {
            entry.hash_full(cache).map(|h| (*entry, h))
        })
        .flatten()
        .collect();

    let mut seen: HashMap<[u8; 32], bool> = HashMap::new();
    let mut dup_paths: Vec<String> = Vec::new();

    for (entry, h) in full_hashes {
        if seen.contains_key(&h) {
            dup_paths.push(entry.display_path());
        } else {
            seen.insert(h, true);
        }
    }

    dup_paths
}