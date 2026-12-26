use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchStatus {
    Matched(PathBuf),
    Ambiguous,
    Missing,
}

/// Builds a fast lookup index of all JSON sidecars grouped by parent directory.
pub fn build_json_index(json_paths: &HashSet<PathBuf>) -> HashMap<PathBuf, Vec<PathBuf>> {
    let mut index: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for path in json_paths {
        if let Some(parent) = path.parent() {
            index
                .entry(parent.to_path_buf())
                .or_default()
                .push(path.clone());
        }
    }
    index
}

/// Multi-pass fuzzy matcher for Google Takeout JSON sidecars:
/// 1. Exact `<file>.json` or `<file>.supplemental-metadata.json`
/// 2. Truncated `<file>.supplemental-...json` (Google's 46-char cap before `.json`)
/// 3. Duplicate counter swap: `IMG_1234(1).jpg` -> `IMG_1234.jpg(1).json` / `...supplemental-metadata(1).json`
/// 4. Edited copy fallback: `IMG_1234-edited.jpg` -> `IMG_1234.jpg`
pub fn match_sidecar(
    media: &Path,
    json_paths: &HashSet<PathBuf>,
    dir_index: &HashMap<PathBuf, Vec<PathBuf>>,
) -> MatchStatus {
    // Pass 1: Exact matches
    for suffix in &[".json", ".supplemental-metadata.json"] {
        let mut candidate = media.as_os_str().to_os_string();
        candidate.push(suffix);
        let cand_path = PathBuf::from(candidate);
        if json_paths.contains(&cand_path) {
            return MatchStatus::Matched(cand_path);
        }
    }

    let parent = match media.parent() {
        Some(p) => p,
        None => return MatchStatus::Missing,
    };
    let dir_jsons = match dir_index.get(parent) {
        Some(list) => list,
        None => return MatchStatus::Missing,
    };

    let file_name = media
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let lower_name = file_name.to_ascii_lowercase();

    // Pass 2: Truncated `.supplemental-metadata` prefix (46-char budget before .json)
    let trunc_candidates: Vec<&PathBuf> = dir_jsons
        .iter()
        .filter(|jp| {
            let jn = jp
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            // Matches `<media>.suppl...json` or truncated stem when filename itself > 46 chars
            jn.starts_with(&format!("{}.", lower_name))
                || (lower_name.len() >= 46 && jn.starts_with(&lower_name[..46]))
        })
        .collect();

    if trunc_candidates.len() == 1 {
        return MatchStatus::Matched(trunc_candidates[0].clone());
    } else if trunc_candidates.len() > 1 {
        return MatchStatus::Ambiguous;
    }

    // Pass 3: Duplicate `(N)` counter swap — e.g. `IMG_1234(1).jpg` -> `IMG_1234.jpg` + `(1).json`
    if let (Some(stem), Some(ext)) = (
        media.file_stem().and_then(|s| s.to_str()),
        media.extension().and_then(|e| e.to_str()),
    ) {
        if stem.ends_with(')') {
            if let Some(open_idx) = stem.rfind('(') {
                let base_stem = &stem[..open_idx];
                let counter = &stem[open_idx..]; // e.g. "(1)"
                let swapped_base = format!("{}.{}", base_stem, ext).to_ascii_lowercase();
                let counter_lower = counter.to_ascii_lowercase();

                for jp in dir_jsons {
                    let jn = jp
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    if jn.starts_with(&swapped_base)
                        && jn.ends_with(&format!("{}.json", counter_lower))
                    {
                        return MatchStatus::Matched(jp.clone());
                    }
                }
            }
        }

        // Pass 4: `-edited` suffix fallback
        if let Some(orig_stem) = stem.strip_suffix("-edited") {
            let orig_path = parent.join(format!("{}.{}", orig_stem, ext));
            if orig_path != media {
                return match_sidecar(&orig_path, json_paths, dir_index);
            }
        }
    }

    MatchStatus::Missing
}