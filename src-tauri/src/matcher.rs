use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const SUPPLEMENTAL_TAG: &str = "supplemental-metadata";

const EDITED_SUFFIXES: &[&str] = &[
    "-edited",
    "-effects",
    "-smile",
    "-mix",
    "-collage",
    "-animation",
    "-bearbeitet",
    "-modifié",
    "-modifie",
    "-editado",
    "-modificato",
    "-bewerkt",
    "-edytowano",
    "-düzenlendi",
    "-duzenlendi",
    "-измененный",
    "-편집됨",
    "-編集済み",
];

const TRASH_FOLDERS: &[&str] = &[
    "trash",
    "bin",
    "papierkorb",
    "corbeille",
    "papelera",
    "cestino",
    "lixeira",
    "prullenbak",
    "kosz",
];

const LIVE_VIDEO_EXTS: &[&str] = &["mp4", "mov", "m4v"];
const LIVE_PHOTO_SIBLING_EXTS: &[&str] = &["heic", "heif", "jpg", "jpeg", "png", "dng"];

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub enum MatchStatus {
    Matched(PathBuf),
    Ambiguous,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetailedMatch {
    Matched(PathBuf),
    Ambiguous(Vec<PathBuf>),
    Missing,
}

/// Returns true if any ancestor folder of `path` is a Google Photos Trash / Bin directory.
pub fn is_in_trash_folder(path: &Path) -> bool {
    path.ancestors().skip(1).any(|ancestor| {
        ancestor
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| TRASH_FOLDERS.contains(&n.trim().to_ascii_lowercase().as_str()))
            .unwrap_or(false)
    })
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

fn take_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn sort_candidates(candidates: &mut [PathBuf]) {
    candidates.sort_by(|a, b| {
        a.as_os_str().len().cmp(&b.as_os_str().len()).then_with(|| {
            a.to_string_lossy()
                .to_lowercase()
                .cmp(&b.to_string_lossy().to_lowercase())
        })
    });
}

/// Checks if a suffix between `<media_name>.` and `.json` is a valid truncation of `supplemental-metadata`
/// (e.g., `supplemental-metadata`, `supplemental-metada`, `supplemental-met`, `suppl`, `s`).
fn is_supplemental_truncation(middle: &str) -> bool {
    if middle.is_empty() {
        return true;
    }
    SUPPLEMENTAL_TAG.starts_with(middle)
}

fn strip_edited_suffix(stem: &str) -> Option<String> {
    let lower = stem.to_lowercase();
    for suffix in EDITED_SUFFIXES {
        if lower.ends_with(suffix) {
            let cut_len = stem.len().saturating_sub(suffix.len());
            if cut_len > 0 && stem.is_char_boundary(cut_len) {
                return Some(stem[..cut_len].to_string());
            }
        }
    }
    None
}

/// Backward-compatible wrapper returning `MatchStatus`.
#[allow(dead_code)]
pub fn match_sidecar(
    media: &Path,
    json_paths: &HashSet<PathBuf>,
    dir_index: &HashMap<PathBuf, Vec<PathBuf>>,
) -> MatchStatus {
    match match_sidecar_detailed(media, json_paths, dir_index) {
        DetailedMatch::Matched(p) => MatchStatus::Matched(p),
        DetailedMatch::Ambiguous(_) => MatchStatus::Ambiguous,
        DetailedMatch::Missing => MatchStatus::Missing,
    }
}

/// Multi-pass fuzzy matcher returning either a unique match, deterministically sorted
/// ambiguous candidates, or Missing.
pub fn match_sidecar_detailed(
    media: &Path,
    json_paths: &HashSet<PathBuf>,
    dir_index: &HashMap<PathBuf, Vec<PathBuf>>,
) -> DetailedMatch {
    match_inner(media, json_paths, dir_index, 0)
}

fn match_inner(
    media: &Path,
    json_paths: &HashSet<PathBuf>,
    dir_index: &HashMap<PathBuf, Vec<PathBuf>>,
    depth: u8,
) -> DetailedMatch {
    if depth > 3 {
        return DetailedMatch::Missing;
    }

    // Pass 1: Exact matches
    for suffix in &[".json", ".supplemental-metadata.json"] {
        let mut candidate = media.as_os_str().to_os_string();
        candidate.push(suffix);
        let cand_path = PathBuf::from(candidate);
        if json_paths.contains(&cand_path) {
            return DetailedMatch::Matched(cand_path);
        }
    }

    let parent = match media.parent() {
        Some(p) => p,
        None => return DetailedMatch::Missing,
    };
    let dir_jsons = match dir_index.get(parent) {
        Some(list) => list,
        None => return DetailedMatch::Missing,
    };

    let file_name = media
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let lower_name = file_name.to_lowercase();
    let name_prefix = format!("{}.", lower_name);

    // Pass 2a: Exact media filename + any truncation of `.supplemental-metadata.json`
    let mut suppl_matches: Vec<PathBuf> = dir_jsons
        .iter()
        .filter(|jp| {
            let jn = jp
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_lowercase();
            if let Some(rest) = jn.strip_prefix(&name_prefix)
                && let Some(middle) = rest.strip_suffix(".json")
            {
                return is_supplemental_truncation(middle);
            }
            false
        })
        .cloned()
        .collect();

    if suppl_matches.len() == 1 {
        return DetailedMatch::Matched(suppl_matches.remove(0));
    } else if suppl_matches.len() > 1 {
        sort_candidates(&mut suppl_matches);
        return DetailedMatch::Ambiguous(suppl_matches);
    }

    // Pass 2b: Long filename truncation (Google caps base names at 46 chars before `.json`)
    // Only matches when the JSON stem is an exact truncation of `lower_name` (or its 46-char
    // prefix plus a `.supplemental-metadata` truncation), never an unrelated longer filename.
    if lower_name.chars().count() >= 46 {
        let trunc46 = take_chars(&lower_name, 46);
        let trunc46_dot = format!("{}.", trunc46);
        let mut trunc_candidates: Vec<PathBuf> = dir_jsons
            .iter()
            .filter(|jp| {
                let jn = jp
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_lowercase();
                let Some(jstem) = jn.strip_suffix(".json") else {
                    return false;
                };
                if jstem == trunc46 {
                    return true;
                }
                if let Some(after) = jstem.strip_prefix(&trunc46_dot)
                    && is_supplemental_truncation(after)
                {
                    return true;
                }
                jstem.starts_with(&trunc46) && lower_name.starts_with(jstem)
            })
            .cloned()
            .collect();

        if trunc_candidates.len() == 1 {
            return DetailedMatch::Matched(trunc_candidates.remove(0));
        } else if trunc_candidates.len() > 1 {
            sort_candidates(&mut trunc_candidates);
            return DetailedMatch::Ambiguous(trunc_candidates);
        }
    }

    if let (Some(stem), Some(ext)) = (
        media.file_stem().and_then(|s| s.to_str()),
        media.extension().and_then(|e| e.to_str()),
    ) {
        // Pass 3: Duplicate `(N)` counter swap
        if stem.ends_with(')')
            && let Some(open_idx) = stem.rfind('(')
        {
            let base_stem = &stem[..open_idx];
            let counter = &stem[open_idx..]; // e.g. "(1)"
            let swapped_base = format!("{}.{}", base_stem, ext).to_lowercase();
            let swapped_trunc46 = if swapped_base.chars().count() >= 46 {
                Some(take_chars(&swapped_base, 46))
            } else {
                None
            };
            let counter_suffix = format!("{}.json", counter.to_lowercase());

            let mut counter_matches: Vec<PathBuf> = dir_jsons
                .iter()
                .filter(|jp| {
                    let jn = jp
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default()
                        .to_lowercase();
                    let starts_match = jn.starts_with(&swapped_base)
                        || swapped_trunc46
                            .as_deref()
                            .map(|t| jn.starts_with(t))
                            .unwrap_or(false);
                    starts_match && jn.ends_with(&counter_suffix)
                })
                .cloned()
                .collect();

            if counter_matches.len() == 1 {
                return DetailedMatch::Matched(counter_matches.remove(0));
            } else if counter_matches.len() > 1 {
                sort_candidates(&mut counter_matches);
                return DetailedMatch::Ambiguous(counter_matches);
            }
        }

        // Pass 4: Localized `-edited` / `-EFFECTS` suffix inheritance
        if let Some(orig_stem) = strip_edited_suffix(stem) {
            let orig_path = parent.join(format!("{}.{}", orig_stem, ext));
            if orig_path != media {
                let res = match_inner(&orig_path, json_paths, dir_index, depth + 1);
                if !matches!(res, DetailedMatch::Missing) {
                    return res;
                }
            }
        }

        // Pass 5: Live Photo pairing (`.MP4`/`.MOV`/`.M4V` -> sibling `.HEIC`/`.JPG` sidecar)
        if LIVE_VIDEO_EXTS.contains(&ext.to_ascii_lowercase().as_str()) {
            for photo_ext in LIVE_PHOTO_SIBLING_EXTS {
                for candidate_ext in &[*photo_ext, &photo_ext.to_ascii_uppercase()] {
                    let sibling = parent.join(format!("{}.{}", stem, candidate_ext));
                    let res = match_inner(&sibling, json_paths, dir_index, depth + 1);
                    if !matches!(res, DetailedMatch::Missing) {
                        return res;
                    }
                }
            }
        }
    }

    DetailedMatch::Missing
}
