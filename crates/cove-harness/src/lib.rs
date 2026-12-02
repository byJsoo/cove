use anyhow::{Context, bail};
use cove_domain::{
    BundleEnvelope, FolderRow, INFO_SCHEMA, InboxState, InfoDoc, InfoFile, InfoInbox,
    OrganizationBundle,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn synthetic_info(index: usize) -> InfoDoc {
    let id = format!("save-{index:05}");
    let inbox = index.is_multiple_of(7);
    InfoDoc {
        schema: INFO_SCHEMA,
        id: id.clone(),
        source: "web".to_string(),
        source_id: format!("synthetic-{id}"),
        url: format!("https://example.com/articles/{index}"),
        title: Some(format!("Synthetic article {index:05}")),
        description: Some("Deterministic native-port fixture".to_string()),
        author: Some(if index.is_multiple_of(2) {
            "Cove Fixture".to_string()
        } else {
            "Pond Compatibility Fixture".to_string()
        }),
        lang: Some("en".to_string()),
        site_name: Some("example.com".to_string()),
        tags: if index.is_multiple_of(3) {
            vec!["reference".to_string(), "benchmark".to_string()]
        } else {
            vec!["benchmark".to_string()]
        },
        folder_ids: vec![if index.is_multiple_of(2) {
            "folder-reading".to_string()
        } else {
            "folder-references".to_string()
        }],
        media_type: Some("text".to_string()),
        saved_at: Some(format!(
            "2024-01-{day:02}T{hour:02}:00:00.000Z",
            day = (index % 28) + 1,
            hour = index % 24
        )),
        created_at: Some("2024-01-01T00:00:00.000Z".to_string()),
        deleted_at: (index % 29 == 28).then(|| "2024-02-01T00:00:00.000Z".to_string()),
        inbox: inbox.then_some(InfoInbox {
            state: Some(InboxState::Review),
            until: None,
        }),
        files: vec![InfoFile {
            kind: "text".to_string(),
            path: "original.txt".to_string(),
            sha256: format!("synthetic-sha256-{index:05}"),
            size: 512,
            mime_type: Some("text/plain".to_string()),
            ..InfoFile::default()
        }],
        ..InfoDoc::default()
    }
}

pub fn write_synthetic_library(path: impl AsRef<Path>, count: usize) -> anyhow::Result<()> {
    let path = path.as_ref();
    if path.exists() && fs::read_dir(path)?.next().is_some() {
        bail!(
            "refusing to write a synthetic Library into non-empty directory {}",
            path.display()
        );
    }
    fs::create_dir_all(path.join("items"))?;
    fs::create_dir_all(path.join("trash"))?;

    let organization = BundleEnvelope {
        schema_version: 1,
        updated_at: 1,
        data: OrganizationBundle {
            folders: vec![
                FolderRow {
                    id: "folder-reading".to_string(),
                    parent_id: None,
                    name: "Reading".to_string(),
                    color: Some("#5b8def".to_string()),
                    sort_order: 0,
                    created_at: 1,
                },
                FolderRow {
                    id: "folder-references".to_string(),
                    parent_id: None,
                    name: "References".to_string(),
                    color: Some("#63a56a".to_string()),
                    sort_order: 1,
                    created_at: 2,
                },
            ],
            ..OrganizationBundle::default()
        },
    };
    fs::write(
        path.join("organization.json"),
        serde_json::to_string_pretty(&organization)?,
    )?;

    for index in 0..count {
        let info = synthetic_info(index);
        let bucket = if info.deleted_at.is_some() {
            "trash"
        } else {
            "items"
        };
        let directory: PathBuf = path.join(bucket).join(format!("{}.info", info.id));
        fs::create_dir_all(&directory)?;
        fs::write(directory.join("original.txt"), synthetic_text(index))?;
        fs::write(
            directory.join("info.json"),
            serde_json::to_string_pretty(&info)?,
        )?;
    }
    Ok(())
}

fn synthetic_text(index: usize) -> String {
    format!(
        "Synthetic Cove fixture {index:05}.\nThis deterministic text stands in for archived web content.\n"
    )
}

pub fn scan_summary(path: &Path) -> anyhow::Result<serde_json::Value> {
    let snapshot = cove_store::scan_library(path).context("scanning Library")?;
    Ok(serde_json::json!({
        "path": snapshot.root,
        "saves": snapshot.saves.len(),
        "live": snapshot.live_count(),
        "trash": snapshot.trash_count(),
        "inbox": snapshot.inbox_count(),
        "folders": snapshot.folders.len(),
        "views": snapshot.views.len(),
        "warnings": snapshot.warnings.len(),
        "scanMs": snapshot.scan_duration.as_secs_f64() * 1000.0,
    }))
}
