use cove_domain::{
    BundleEnvelope, FolderRow, INFO_SCHEMA, InfoDoc, OrganizationBundle, SaveSummary, ViewRow,
};
use rusqlite::{Connection, params};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid Library path: {0}")]
    InvalidLibrary(PathBuf),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

#[derive(Clone, Debug)]
pub struct ScanWarning {
    pub path: PathBuf,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
pub struct LibrarySnapshot {
    pub root: PathBuf,
    pub saves: Vec<SaveSummary>,
    pub folders: Vec<FolderRow>,
    pub views: Vec<ViewRow>,
    pub warnings: Vec<ScanWarning>,
    pub scan_duration: Duration,
}

impl LibrarySnapshot {
    pub fn live_count(&self) -> usize {
        self.saves.iter().filter(|save| !save.is_deleted()).count()
    }

    pub fn trash_count(&self) -> usize {
        self.saves.iter().filter(|save| save.is_deleted()).count()
    }

    pub fn inbox_count(&self) -> usize {
        self.saves
            .iter()
            .filter(|save| {
                !save.is_deleted()
                    && matches!(
                        save.inbox_state,
                        Some(cove_domain::InboxState::Review | cove_domain::InboxState::Snoozed)
                    )
            })
            .count()
    }
}

pub fn scan_library(root: impl AsRef<Path>) -> Result<LibrarySnapshot, StoreError> {
    let started = Instant::now();
    let root = root.as_ref().to_path_buf();
    if !root.is_dir() {
        return Err(StoreError::InvalidLibrary(root));
    }

    let mut warnings = Vec::new();
    let organization = read_organization(&root, &mut warnings);
    let mut saves = Vec::new();

    for bucket in ["items", "trash"] {
        let directory = root.join(bucket);
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(StoreError::Io {
                    path: directory,
                    source,
                });
            }
        };

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(source) => {
                    warnings.push(ScanWarning {
                        path: directory.clone(),
                        message: format!("could not read an entry: {source}"),
                    });
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy().to_string();
            if !is_save_folder_name(&name) || !entry.path().is_dir() {
                continue;
            }
            let info_path = entry.path().join("info.json");
            let text = match fs::read_to_string(&info_path) {
                Ok(text) => text,
                Err(source) => {
                    warnings.push(ScanWarning {
                        path: info_path,
                        message: format!("could not read info.json: {source}"),
                    });
                    continue;
                }
            };
            match serde_json::from_str::<InfoDoc>(&text) {
                Ok(info) => {
                    if info.schema != INFO_SCHEMA {
                        warnings.push(ScanWarning {
                            path: info_path.clone(),
                            message: format!(
                                "info schema {} is not supported schema {INFO_SCHEMA}",
                                info.schema
                            ),
                        });
                    }
                    if info.id.trim().is_empty() {
                        warnings.push(ScanWarning {
                            path: info_path.clone(),
                            message: "info.json has no Save id".to_string(),
                        });
                        continue;
                    }
                    saves.push(SaveSummary::from(info));
                }
                Err(error) => warnings.push(ScanWarning {
                    path: info_path,
                    message: format!("could not parse info.json: {error}"),
                }),
            }
        }
    }

    saves.sort_by(|left, right| {
        right
            .saved_at
            .cmp(&left.saved_at)
            .then_with(|| left.id.cmp(&right.id))
    });

    Ok(LibrarySnapshot {
        root,
        saves,
        folders: organization.folders,
        views: organization.views,
        warnings,
        scan_duration: started.elapsed(),
    })
}

fn read_organization(root: &Path, warnings: &mut Vec<ScanWarning>) -> OrganizationBundle {
    let path = root.join("organization.json");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return OrganizationBundle::default();
        }
        Err(error) => {
            warnings.push(ScanWarning {
                path,
                message: format!("could not read organization.json: {error}"),
            });
            return OrganizationBundle::default();
        }
    };
    match serde_json::from_str::<BundleEnvelope<OrganizationBundle>>(&text) {
        Ok(envelope) => envelope.data,
        Err(error) => {
            warnings.push(ScanWarning {
                path,
                message: format!("could not parse organization.json: {error}"),
            });
            OrganizationBundle::default()
        }
    }
}

pub fn is_save_folder_name(name: &str) -> bool {
    name.ends_with(".info") && !name.starts_with('.') && !name.starts_with("._")
}

pub struct LibraryIndex {
    connection: Connection,
}

impl LibraryIndex {
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let connection = Connection::open_in_memory()?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.execute_batch(
            "
            create table if not exists saves (
              id text primary key,
              source text not null,
              source_id text not null,
              url text not null,
              title text not null,
              author text,
              site_name text,
              media_type text,
              tags_json text not null,
              folder_ids_json text not null,
              file_count integer not null,
              byte_size integer not null,
              saved_at text,
              deleted_at text,
              inbox_state text
            );
            create index if not exists saves_live_saved_at_idx
              on saves(saved_at desc, id)
              where deleted_at is null;
            ",
        )?;
        Ok(Self { connection })
    }

    pub fn rebuild(&mut self, saves: &[SaveSummary]) -> Result<(), StoreError> {
        let transaction = self.connection.transaction()?;
        transaction.execute("delete from saves", [])?;
        {
            let mut statement = transaction.prepare(
                "insert into saves (
                  id, source, source_id, url, title, author, site_name, media_type,
                  tags_json, folder_ids_json, file_count, byte_size, saved_at, deleted_at, inbox_state
                ) values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )?;
            for save in saves {
                statement.execute(params![
                    save.id,
                    save.source,
                    save.source_id,
                    save.url,
                    save.title,
                    save.author,
                    save.site_name,
                    save.media_type,
                    serde_json::to_string(&save.tags).unwrap_or_else(|_| "[]".to_string()),
                    serde_json::to_string(&save.folder_ids).unwrap_or_else(|_| "[]".to_string()),
                    save.file_count as i64,
                    save.byte_size as i64,
                    save.saved_at,
                    save.deleted_at,
                    save.inbox_state.map(|state| match state {
                        cove_domain::InboxState::Review => "review",
                        cove_domain::InboxState::Snoozed => "snoozed",
                        cove_domain::InboxState::Processed => "processed",
                    }),
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn save_count(&self) -> Result<i64, StoreError> {
        Ok(self
            .connection
            .query_row("select count(*) from saves", [], |row| row.get(0))?)
    }

    pub fn live_count(&self) -> Result<i64, StoreError> {
        Ok(self.connection.query_row(
            "select count(*) from saves where deleted_at is null",
            [],
            |row| row.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cove_domain::{InboxState, InfoFile, InfoInbox};
    use std::fs;

    fn info(id: &str, title: &str, deleted: bool) -> InfoDoc {
        InfoDoc {
            schema: INFO_SCHEMA,
            id: id.to_string(),
            source: "web".to_string(),
            source_id: format!("source-{id}"),
            url: format!("https://example.com/{id}"),
            title: Some(title.to_string()),
            author: Some("Fixture Author".to_string()),
            tags: vec!["reference".to_string()],
            folder_ids: vec!["folder-1".to_string()],
            media_type: Some("text".to_string()),
            saved_at: Some("2024-01-02T03:04:05.000Z".to_string()),
            created_at: Some("2024-01-02T03:04:05.000Z".to_string()),
            deleted_at: deleted.then(|| "2024-01-03T00:00:00.000Z".to_string()),
            inbox: Some(InfoInbox {
                state: Some(InboxState::Review),
                until: None,
            }),
            files: vec![InfoFile {
                kind: "text".to_string(),
                path: "original.txt".to_string(),
                sha256: "fixture".to_string(),
                size: 12,
                ..InfoFile::default()
            }],
            ..InfoDoc::default()
        }
    }

    fn write_save(root: &Path, bucket: &str, info: &InfoDoc) {
        let directory = root.join(bucket).join(format!("{}.info", info.id));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("original.txt"), "fixture text").unwrap();
        fs::write(
            directory.join("info.json"),
            serde_json::to_string_pretty(info).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn scans_items_trash_and_organization_without_writing() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path();
        write_save(root, "items", &info("alpha", "Alpha", false));
        write_save(root, "trash", &info("beta", "Beta", true));
        fs::write(
            root.join("organization.json"),
            serde_json::to_string_pretty(&BundleEnvelope {
                schema_version: 1,
                updated_at: 1,
                data: OrganizationBundle {
                    folders: vec![FolderRow {
                        id: "folder-1".to_string(),
                        name: "References".to_string(),
                        ..FolderRow::default()
                    }],
                    ..OrganizationBundle::default()
                },
            })
            .unwrap(),
        )
        .unwrap();

        let before = fs::read_to_string(root.join("organization.json")).unwrap();
        let snapshot = scan_library(root).unwrap();
        assert_eq!(snapshot.saves.len(), 2);
        assert_eq!(snapshot.live_count(), 1);
        assert_eq!(snapshot.trash_count(), 1);
        assert_eq!(snapshot.inbox_count(), 1);
        assert_eq!(snapshot.folders[0].name, "References");
        assert!(snapshot.warnings.is_empty());
        assert_eq!(
            fs::read_to_string(root.join("organization.json")).unwrap(),
            before
        );
    }

    #[test]
    fn malformed_records_become_warnings_not_scan_failures() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path();
        let directory = root.join("items").join("broken.info");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("info.json"), "not json").unwrap();

        let snapshot = scan_library(root).unwrap();
        assert!(snapshot.saves.is_empty());
        assert_eq!(snapshot.warnings.len(), 1);
    }

    #[test]
    fn parses_upstream_schema_v4_fixture_shape() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path();
        let directory = root.join("items").join("golden.info");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("info.json"),
            r#"{
              "userData": {
                "rating": null,
                "favorite": false,
                "dominantColors": [],
                "primaryColor": null,
                "rotate": 0,
                "flipX": false,
                "flipY": false,
                "crop": null
              },
              "inbox": { "state": "review" },
              "schema": 4,
              "id": "golden",
              "source": "web",
              "sourceId": "web-golden",
              "url": "https://example.com/golden",
              "title": null,
              "description": null,
              "author": "Fixture Author",
              "lang": "en",
              "siteName": "Example",
              "notes": null,
              "tags": ["reference"],
              "folderIds": ["folder-1"],
              "mediaType": "text",
              "coverIndex": 0,
              "width": null,
              "height": null,
              "publishedAt": null,
              "savedAt": "2024-01-02T03:04:05.000Z",
              "createdAt": "2024-01-02T03:04:05.000Z",
              "deletedAt": null,
              "files": [
                {
                  "kind": "text",
                  "path": "original.txt",
                  "sha256": "fixture",
                  "size": 12,
                  "mimeType": "text/plain"
                }
              ]
            }"#,
        )
        .unwrap();
        fs::write(
            root.join("organization.json"),
            r#"{
              "schemaVersion": 1,
              "updatedAt": 1704159845000,
              "data": {
                "folders": [
                  {
                    "id": "folder-1",
                    "parent_id": null,
                    "name": "References",
                    "color": null,
                    "sort_order": 0,
                    "created_at": 1704159845000
                  }
                ],
                "folderMetadata": [
                  {
                    "folder_id": "folder-1",
                    "description": null,
                    "external_link": null
                  }
                ],
                "views": [
                  {
                    "id": "view-1",
                    "name": "Reference View",
                    "kind": "saved_view",
                    "parent_id": null,
                    "question": null,
                    "query": "",
                    "sort_key": "saved_at",
                    "sort_dir": "desc",
                    "layout": null,
                    "sort_order": 0,
                    "created_at": 1704159845000
                  }
                ]
              }
            }"#,
        )
        .unwrap();

        let snapshot = scan_library(root).unwrap();
        assert!(snapshot.warnings.is_empty());
        assert_eq!(snapshot.saves.len(), 1);
        assert_eq!(snapshot.saves[0].title, "Example");
        assert_eq!(snapshot.inbox_count(), 1);
        assert_eq!(snapshot.folders.len(), 1);
        assert_eq!(snapshot.views.len(), 1);
    }

    #[test]
    fn rebuilds_the_read_model_in_sqlite() {
        let temporary = tempfile::tempdir().unwrap();
        write_save(temporary.path(), "items", &info("alpha", "Alpha", false));
        write_save(temporary.path(), "trash", &info("beta", "Beta", true));
        let snapshot = scan_library(temporary.path()).unwrap();
        let mut index = LibraryIndex::open_in_memory().unwrap();
        index.rebuild(&snapshot.saves).unwrap();
        assert_eq!(index.save_count().unwrap(), 2);
        assert_eq!(index.live_count().unwrap(), 1);
    }
}
