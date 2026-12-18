use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use cove_domain::InfoDoc;

#[derive(Clone, Debug)]
pub struct GridItem {
    pub id: String,
    pub title: String,
    pub date_label: String,
    pub saved_at: String,
    pub width: u64,
    pub height: u64,
    pub thumbnail_path: PathBuf,
    pub thumbnail_size: u64,
}

#[derive(Clone, Debug)]
pub struct ScanReport {
    pub items: Vec<GridItem>,
    pub elapsed_ms: f64,
    pub folders_seen: usize,
    pub skipped: usize,
}

pub fn scan_library(library: &Path) -> Result<ScanReport> {
    let started = Instant::now();
    let items_dir = library.join("items");

    if !items_dir.is_dir() {
        bail!(
            "Library items directory does not exist: {}",
            items_dir.display()
        );
    }

    let mut items = Vec::new();
    let mut folders_seen = 0;
    let mut skipped = 0;

    for entry in fs::read_dir(&items_dir)
        .with_context(|| format!("failed to read {}", items_dir.display()))?
    {
        let entry = entry?;
        let folder = entry.path();

        if folder.extension().and_then(|extension| extension.to_str()) != Some("info") {
            continue;
        }

        folders_seen += 1;
        let info_path = folder.join("info.json");
        let Ok(bytes) = fs::read(&info_path) else {
            skipped += 1;
            continue;
        };
        let Ok(info) = serde_json::from_slice::<InfoDoc>(&bytes) else {
            skipped += 1;
            continue;
        };

        if info.deleted_at.is_some() || info.media_type.as_deref() != Some("image") {
            skipped += 1;
            continue;
        }

        let thumbnail = info
            .files
            .iter()
            .find(|file| file.kind == "thumbnail")
            .or_else(|| info.files.iter().find(|file| file.kind == "image"));

        let Some(file) = thumbnail else {
            skipped += 1;
            continue;
        };

        let width = file.width.or(info.width).unwrap_or(1).max(1);
        let height = file.height.or(info.height).unwrap_or(1).max(1);
        let saved_at = info
            .saved_at
            .clone()
            .or(info.created_at.clone())
            .unwrap_or_default();

        items.push(GridItem {
            id: info.id.clone(),
            title: info
                .title
                .clone()
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| "Untitled Save".to_string()),
            date_label: saved_at.chars().take(10).collect(),
            saved_at,
            width,
            height,
            thumbnail_path: folder.join(&file.path),
            thumbnail_size: file.size,
        });
    }

    items.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then_with(|| a.id.cmp(&b.id)));

    Ok(ScanReport {
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        items,
        folders_seen,
        skipped,
    })
}
