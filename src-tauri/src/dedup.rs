use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

fn hash_prefix(path: &Path) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut buf = [0u8; 65_536]; // 64 KB
    let n = file.read(&mut buf).ok()?;
    Some(*blake3::hash(&buf[..n]).as_bytes())
}

fn hash_full(path: &Path) -> Option<[u8; 32]> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 131_072]; // 128 KB chunks
    loop {
        let n = reader.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(*hasher.finalize().as_bytes())
}


/// Returns the paths of duplicate media files (extra copies beyond the first).
pub fn find_duplicates(media_files: &[(PathBuf, u64)]) -> Vec<String> {
    let mut by_size: HashMap<u64, Vec<&PathBuf>> = HashMap::new();
    for (path, size) in media_files {
        if *size > 0 {
            by_size.entry(*size).or_default().push(path);
        }
    }

    let size_candidates: Vec<&PathBuf> = by_size
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();

    if size_candidates.is_empty() {
        return Vec::new();
    }

    let prefix_hashes: Vec<(&PathBuf, [u8; 32])> = size_candidates
        .par_iter()
        .filter_map(|p| hash_prefix(p).map(|h| (*p, h)))
        .collect();

    let mut by_prefix: HashMap<[u8; 32], Vec<&PathBuf>> = HashMap::new();
    for (p, h) in prefix_hashes {
        by_prefix.entry(h).or_default().push(p);
    }

    let full_candidates: Vec<&PathBuf> = by_prefix
        .into_values()
        .filter(|group| group.len() > 1)
        .flatten()
        .collect();

    if full_candidates.is_empty() {
        return Vec::new();
    }

    let full_hashes: Vec<(&PathBuf, [u8; 32])> = full_candidates
        .par_iter()
        .filter_map(|p| hash_full(p).map(|h| (*p, h)))
        .collect();

    let mut seen: HashMap<[u8; 32], bool> = HashMap::new();
    let mut dup_paths: Vec<String> = Vec::new();

    for (p, h) in full_hashes {
        if seen.contains_key(&h) {
            dup_paths.push(p.to_string_lossy().into_owned());
        } else {
            seen.insert(h, true);
        }
    }

    dup_paths
}