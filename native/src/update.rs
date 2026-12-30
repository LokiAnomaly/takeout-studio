// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Loki Δ∇∆ (LokiAnomaly)
//! Asks GitHub whether a newer release of this port exists. Nothing is downloaded or installed.

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const LATEST: &str = "https://api.github.com/repos/LokiAnomaly/takeout-studio/releases/latest";
pub const RELEASES: &str = "https://github.com/LokiAnomaly/takeout-studio/releases";

/// The tag of the latest release if it is newer than this build, otherwise `None`.
pub fn newer_release() -> Result<Option<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .https_only(true)
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    let body = agent
        .get(LATEST)
        .header("User-Agent", "takeout-studio-native")
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut response| response.body_mut().read_to_string())
        .map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let tag = json["tag_name"].as_str().ok_or("the release has no tag")?;
    let latest = version(tag).ok_or_else(|| format!("unrecognised release tag {tag}"))?;
    Ok((Some(latest) > version(env!("CARGO_PKG_VERSION"))).then(|| tag.to_string()))
}

/// Reads "v1.2.3" or "1.2.3" as numbers, so that 0.1.10 sorts after 0.1.9.
fn version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.trim_start_matches(['v', 'V']).split('.').map(|p| p.parse().ok());
    let numbers = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(numbers)
}

#[cfg(test)]
mod tests {
    use super::version;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(version("v0.1.10") > version("v0.1.9"));
        assert!(version("V0.2.0") > version("0.1.1"));
        assert_eq!(version("v0.1.1"), version("0.1.1"));
        assert_eq!(version("nightly"), None);
        assert_eq!(version("1.2"), None);
    }
}
