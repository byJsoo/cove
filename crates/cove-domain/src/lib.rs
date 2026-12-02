use serde::{Deserialize, Serialize};

pub const INFO_SCHEMA: u32 = 4;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct CropRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SaveUserData {
    pub rating: Option<f64>,
    pub favorite: bool,
    pub dominant_colors: Vec<String>,
    pub primary_color: Option<String>,
    pub rotate: f64,
    pub flip_x: bool,
    pub flip_y: bool,
    pub crop: Option<CropRect>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum InboxState {
    Review,
    Snoozed,
    Processed,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct InfoInbox {
    pub state: Option<InboxState>,
    pub until: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct InfoFile {
    pub kind: String,
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub source_url: Option<String>,
    pub mime_type: Option<String>,
    pub width: Option<u64>,
    pub height: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct InfoDoc {
    pub user_data: Option<SaveUserData>,
    pub inbox: Option<InfoInbox>,
    pub schema: u32,
    pub id: String,
    pub source: String,
    pub source_id: String,
    pub imported_from: Option<String>,
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    pub lang: Option<String>,
    pub site_name: Option<String>,
    pub notes: Option<String>,
    pub tags: Vec<String>,
    pub folder_ids: Vec<String>,
    pub media_type: Option<String>,
    pub cover_index: u32,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub published_at: Option<String>,
    pub saved_at: Option<String>,
    pub created_at: Option<String>,
    pub deleted_at: Option<String>,
    pub files: Vec<InfoFile>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SaveSummary {
    pub id: String,
    pub source: String,
    pub source_id: String,
    pub url: String,
    pub title: String,
    pub author: Option<String>,
    pub site_name: Option<String>,
    pub media_type: Option<String>,
    pub tags: Vec<String>,
    pub folder_ids: Vec<String>,
    pub file_count: usize,
    pub byte_size: u64,
    pub saved_at: Option<String>,
    pub deleted_at: Option<String>,
    pub inbox_state: Option<InboxState>,
}

impl SaveSummary {
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub fn search_text(&self) -> String {
        [
            Some(self.title.as_str()),
            self.author.as_deref(),
            self.site_name.as_deref(),
            Some(self.url.as_str()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase()
    }
}

impl From<InfoDoc> for SaveSummary {
    fn from(info: InfoDoc) -> Self {
        let title = info
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .or(info.site_name.clone())
            .or(info.author.clone())
            .unwrap_or_else(|| "Untitled Save".to_string());
        Self {
            id: info.id,
            source: info.source,
            source_id: info.source_id,
            url: info.url,
            title,
            author: info.author,
            site_name: info.site_name,
            media_type: info.media_type,
            tags: info.tags,
            folder_ids: info.folder_ids,
            file_count: info.files.len(),
            byte_size: info.files.iter().map(|file| file.size).sum(),
            saved_at: info.saved_at,
            deleted_at: info.deleted_at,
            inbox_state: info.inbox.and_then(|inbox| inbox.state),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", default)]
pub struct FolderRow {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub color: Option<String>,
    pub sort_order: i64,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", default)]
pub struct FolderMetadataRow {
    pub folder_id: String,
    pub description: Option<String>,
    pub external_link: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", default)]
pub struct ViewRow {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub parent_id: Option<String>,
    pub question: Option<String>,
    pub query: String,
    pub sort_key: String,
    pub sort_dir: String,
    pub layout: Option<String>,
    pub sort_order: i64,
    pub created_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct OrganizationBundle {
    pub folders: Vec<FolderRow>,
    pub folder_metadata: Vec<FolderMetadataRow>,
    pub views: Vec<ViewRow>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BundleEnvelope<T> {
    pub schema_version: u32,
    pub updated_at: u64,
    pub data: T,
}
