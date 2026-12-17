use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// A document conversion output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormat {
    Html,
    Pdf,
    Epub,
    Daisy,
    Docx,
    Brf,
    /// eBraille, the braille e-book format: a document's braille as an
    /// `.ebrl` package.
    Ebraille,
    Mp3,
    OfflineHtml,
    Mobi,
    HtmlStream,
}

impl OutputFormat {
    /// Every format, which the client tells the server it knows (see
    /// [`OutputFormat::known_list`]).
    pub(crate) const ALL: [OutputFormat; 11] = [
        OutputFormat::Html,
        OutputFormat::Pdf,
        OutputFormat::Epub,
        OutputFormat::Daisy,
        OutputFormat::Docx,
        OutputFormat::Brf,
        OutputFormat::Ebraille,
        OutputFormat::Mp3,
        OutputFormat::OfflineHtml,
        OutputFormat::Mobi,
        OutputFormat::HtmlStream,
    ];

    /// The formats this client knows, comma-separated, for the
    /// `scribe-output-formats` header. The server leaves the others out of its
    /// lists of outputs, so a format added after this client was released
    /// doesn't reach it.
    pub(crate) fn known_list() -> String {
        Self::ALL.map(|f| f.as_str()).join(",")
    }

    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            OutputFormat::Html => "html",
            OutputFormat::Pdf => "pdf",
            OutputFormat::Epub => "epub",
            OutputFormat::Daisy => "daisy",
            OutputFormat::Docx => "docx",
            OutputFormat::Brf => "brf",
            OutputFormat::Ebraille => "ebraille",
            OutputFormat::Mp3 => "mp3",
            OutputFormat::OfflineHtml => "offline_html",
            OutputFormat::Mobi => "mobi",
            OutputFormat::HtmlStream => "html_stream",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "html" => OutputFormat::Html,
            "pdf" => OutputFormat::Pdf,
            "epub" => OutputFormat::Epub,
            "daisy" => OutputFormat::Daisy,
            "docx" => OutputFormat::Docx,
            "brf" => OutputFormat::Brf,
            "ebraille" => OutputFormat::Ebraille,
            "mp3" => OutputFormat::Mp3,
            "offline_html" => OutputFormat::OfflineHtml,
            "mobi" => OutputFormat::Mobi,
            "html_stream" => OutputFormat::HtmlStream,
            _ => return None,
        })
    }
}

/// The current stage of a document conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Queue,
    Start,
    Convert,
    AddImageDescriptions,
    Complete,
}

impl Stage {
    #[must_use]
    pub fn is_complete(&self) -> bool {
        matches!(self, Stage::Complete)
    }

    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Stage::Queue => "queue",
            Stage::Start => "start",
            Stage::Convert => "convert",
            Stage::AddImageDescriptions => "add_image_descriptions",
            Stage::Complete => "complete",
        }
    }
}

/// One row from `GET /api/documents/:id/outputs`.
#[derive(Debug, Clone, Deserialize)]
pub struct Output {
    pub format: OutputFormat,
    pub stage: Stage,
    pub progress: f64,
    pub estimated_time_remaining: Option<i64>,
    pub is_preview: bool,
    /// Whether the server offers this output as a download. The in-app HTML
    /// preview formats are not. Defaults to true for a server that predates
    /// the field.
    #[serde(default = "default_true")]
    pub downloadable: bool,
}

/// Output rows, leaving out any in a format this client doesn't know. A server
/// newer than the client can have formats the client has never heard of, and
/// one of those mustn't make the whole list unreadable, which for the document
/// list would be every document. A row that's malformed in any other way is
/// still an error.
fn known_outputs<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Output>, D::Error> {
    Vec::<serde_json::Value>::deserialize(deserializer)?
        .into_iter()
        .filter(
            |row| match row.get("format").and_then(serde_json::Value::as_str) {
                Some(format) => OutputFormat::parse(format).is_some(),
                None => true,
            },
        )
        .map(|row| serde_json::from_value(row).map_err(serde::de::Error::custom))
        .collect()
}

fn default_true() -> bool {
    true
}

/// A downloaded output, with the name the server says to save it under.
#[derive(Debug, Clone)]
pub struct Download {
    pub data: Vec<u8>,
    /// From the response's `Content-Disposition`, or `None` if it had no
    /// usable file name.
    pub file_name: Option<String>,
}

/// One of a document's stored files, such as an image its reading view
/// shows, from [`ScribeClient::document_file`](crate::ScribeClient::document_file).
#[derive(Debug, Clone)]
pub struct DocumentFile {
    pub data: Vec<u8>,
    /// The response's `Content-Type`, for a web view to be told what it is.
    pub content_type: Option<String>,
}

/// Response body of `POST /api/documents`.
#[derive(Debug, Clone, Deserialize)]
pub struct CreatedDocument {
    pub document_id: String,
}

/// The result of `GET /api/documents/:id/outputs`.
#[derive(Debug, Clone, Deserialize)]
pub struct OutputList {
    #[serde(deserialize_with = "known_outputs")]
    pub outputs: Vec<Output>,
    /// The document is a password-protected file that hasn't been unlocked
    /// yet. It has no outputs at all while this is true, so an empty
    /// `outputs` alone doesn't distinguish "locked" from "not started".
    #[serde(default)]
    pub is_password_needed: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct OutputListResponse {
    #[serde(deserialize_with = "known_outputs")]
    pub outputs: Vec<Output>,
    #[serde(default)]
    pub is_password_needed: bool,
}

/// One row from `GET /api/documents`.
#[derive(Debug, Clone, Deserialize)]
pub struct DocumentSummary {
    pub id: String,
    /// `None` if the document hasn't been titled yet (e.g. a URL-sourced
    /// document before the converter has determined one).
    pub title: Option<String>,
    pub page_count: Option<i64>,
    /// ISO 8601 UTC timestamp of when the document was created.
    pub inserted_at: String,
    /// The document is a password-protected file that hasn't been unlocked
    /// yet, so it has no outputs and nothing can be downloaded from it.
    #[serde(default)]
    pub is_password_needed: bool,
    #[serde(deserialize_with = "known_outputs")]
    pub outputs: Vec<Output>,
}

/// The result of `GET /api/documents`.
#[derive(Debug, Clone, Deserialize)]
pub struct DocumentList {
    pub documents: Vec<DocumentSummary>,
    pub pages_remaining: Option<i64>,
    /// Whether to put buying pages in front of the user, such as on the home
    /// screen. The server decides: it is true for an individual account with
    /// only trial pages or few pages left. False from a server that predates
    /// it.
    pub suggest_buying_pages: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DocumentListResponse {
    pub documents: Vec<DocumentSummary>,
    pub pages_remaining: Option<i64>,
    #[serde(default)]
    pub suggest_buying_pages: bool,
}

/// One row from `GET /api/documents/trash`.
#[derive(Debug, Clone, Deserialize)]
pub struct TrashedDocument {
    pub id: String,
    pub title: Option<String>,
    pub page_count: Option<i64>,
    /// ISO 8601 UTC timestamp of when the document was created.
    pub inserted_at: String,
    /// ISO 8601 UTC timestamp of when the document was moved to the trash.
    pub trashed_at: String,
    /// ISO 8601 UTC timestamp of when the document will be permanently
    /// deleted if it isn't recovered first.
    pub permanently_delete_at: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TrashedDocumentListResponse {
    pub documents: Vec<TrashedDocument>,
}

/// A document's current conversion settings
#[allow(clippy::struct_excessive_bools)] // mirrors the server's flat settings shape
#[derive(Debug, Clone, Deserialize)]
pub struct Settings {
    pub language: Option<String>,
    pub dialects: serde_json::Value,
    pub voices: serde_json::Value,
    pub tts_gender: Option<String>,
    pub tts_rate: f64,
    pub braille_translation_table: String,
    pub braille_cells_per_line: i64,
    pub braille_split_into_pages: bool,
    pub braille_lines_per_page: i64,
    pub large_print: bool,
    /// The paper large print is laid out on: `"letter"` or `"a4"`, the
    /// server's guess from the user's country until one is chosen. `None`
    /// from a server that predates the setting, so a client can leave it out.
    #[serde(default)]
    pub paper_size: Option<String>,
    /// The code math is brailled in: `"nemeth"` or `"ueb"`, or an empty
    /// string for the default of the braille's language. `None` from a
    /// server that predates the setting, so a client can leave it out.
    #[serde(default)]
    pub braille_math_code: Option<String>,
    pub add_image_descriptions: bool,
    pub math: bool,
    pub notify_when_complete: bool,
}

/// The server takes `dialects` and `voices` as strings holding JSON, though
/// it gives them back decoded, so an object written back as it was read is
/// sent as its JSON. A string is sent as it is.
#[allow(clippy::ref_option, reason = "serde's serialize_with signature")]
fn as_json_string<S: serde::Serializer>(
    value: &Option<serde_json::Value>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(serde_json::Value::String(text)) => serializer.serialize_str(text),
        Some(other) => serializer.serialize_str(&other.to_string()),
        None => serializer.serialize_none(),
    }
}

/// A partial update to a document's conversion settings
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SettingsUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Language code to dialect locale. An object is sent as the string of
    /// JSON the server takes.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "as_json_string"
    )]
    pub dialects: Option<serde_json::Value>,
    /// Dialect locale to voice short name, sent as `dialects` is.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "as_json_string"
    )]
    pub voices: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_gender: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tts_rate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub braille_translation_table: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub braille_cells_per_line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub braille_split_into_pages: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub braille_lines_per_page: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large_print: Option<bool>,
    /// `"letter"` or `"a4"`, or an empty string to go back to the server's
    /// guess. A server that predates the setting ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_size: Option<String>,
    /// `"nemeth"` or `"ueb"`, or an empty string to go back to the default
    /// of the braille's language. A server that predates the setting
    /// ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub braille_math_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_image_descriptions: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub math: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_when_complete: Option<bool>,
}

/// A user's push-notification preference. One flag today, on purpose —
/// device tokens are per-device, so this is user-scoped, not per-document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificationSettings {
    pub push_notify_when_complete: bool,
}

/// The authenticated user's name, email, phone number, and (if the account
/// belongs to a real organization rather than an individual) organization
/// name, for read-only display in the app's Account screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountInfo {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: Option<String>,
    pub phone_number: Option<String>,
    pub organization_name: Option<String>,
}

/// What the account can spend and what it pays for, from `GET /api/billing`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillingStatus {
    pub pages_remaining: i64,
    /// The active subscription, or `None` if the account has none.
    pub subscription: Option<BillingSubscription>,
    /// The UUID to set as the `appAccountToken` of every App Store purchase,
    /// and the `obfuscatedAccountId` of every Google Play purchase, so the
    /// server credits it to this account and no other.
    pub app_account_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillingSubscription {
    /// `"app_store"` for a subscription bought in the App Store,
    /// `"google_play"` for one bought through Google Play, and `"web"` for one
    /// bought any other way. An app must not offer to replace a subscription
    /// another store bills.
    pub store: String,
    /// ISO 8601 UTC timestamp of the next renewal, if the server knows it.
    pub renews_at: Option<String>,
}

/// A product on sale in the App Store or Google Play, from
/// `GET /api/app_store/products` or `GET /api/google_play/products`. The
/// server decides what is on sale, so a special can be offered without a new
/// app; the store supplies the name and price.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStoreProduct {
    /// The product ID to ask the store for.
    pub id: String,
    /// `"page_pack"` or `"subscription"`. Skip any other kind.
    pub kind: String,
    /// The pages a page pack adds, or a subscription adds each billing period.
    pub pages: i64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AppStoreProductsResponse {
    pub products: Vec<AppStoreProduct>,
}

/// A `(display_name, language_code)` pair from `GET /api/settings/languages`.
#[derive(Debug, Clone, Deserialize)]
pub struct Language(pub String, pub String);

/// A `(display_name, locale)` pair from `GET /api/settings/dialects`.
#[derive(Debug, Clone, Deserialize)]
pub struct Dialect(pub String, pub String);

/// A `(display_name, table_id)` pair from `GET /api/settings/braille_tables`.
#[derive(Debug, Clone, Deserialize)]
pub struct BrailleTable(pub String, pub String);

/// A `(display_name, voice_short_name, has_sample)` triple from
/// `GET /api/settings/voices`.
#[derive(Debug, Clone, Deserialize)]
pub struct Voice(pub String, pub String, pub bool);

#[derive(Debug, Deserialize)]
pub(crate) struct LanguagesResponse {
    pub languages: Vec<Language>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DialectsResponse {
    pub dialects: HashMap<String, Vec<Dialect>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BrailleTablesResponse {
    pub braille_tables: Vec<BrailleTable>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct VoicesResponse {
    pub voices: HashMap<String, Vec<Voice>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_is_in_all_once() {
        // A format added to the enum fails to compile here until it's given
        // a place, and then this fails until it's in ALL, so the server is
        // told about it.
        let place = |f: OutputFormat| match f {
            OutputFormat::Html => 0,
            OutputFormat::Pdf => 1,
            OutputFormat::Epub => 2,
            OutputFormat::Daisy => 3,
            OutputFormat::Docx => 4,
            OutputFormat::Brf => 5,
            OutputFormat::Ebraille => 6,
            OutputFormat::Mp3 => 7,
            OutputFormat::OfflineHtml => 8,
            OutputFormat::Mobi => 9,
            OutputFormat::HtmlStream => 10,
        };
        let places: Vec<usize> = OutputFormat::ALL.iter().map(|f| place(*f)).collect();
        assert_eq!(places, (0..OutputFormat::ALL.len()).collect::<Vec<_>>());
    }

    #[test]
    fn output_format_as_str_and_parse_round_trip() {
        let all = OutputFormat::ALL;
        for format in all {
            assert_eq!(OutputFormat::parse(format.as_str()), Some(format));
        }
        assert_eq!(OutputFormat::parse("not_a_format"), None);
    }

    #[test]
    fn only_the_complete_stage_reports_is_complete() {
        let all = [
            Stage::Queue,
            Stage::Start,
            Stage::Convert,
            Stage::AddImageDescriptions,
            Stage::Complete,
        ];
        for stage in all {
            assert_eq!(stage.is_complete(), stage == Stage::Complete);
        }
    }

    #[test]
    fn stage_as_str_round_trips_through_json() {
        let all = [
            (Stage::Queue, "queue"),
            (Stage::Start, "start"),
            (Stage::Convert, "convert"),
            (Stage::AddImageDescriptions, "add_image_descriptions"),
            (Stage::Complete, "complete"),
        ];
        for (stage, expected) in all {
            assert_eq!(stage.as_str(), expected);
            let deserialized: Stage = serde_json::from_str(&format!("{expected:?}")).unwrap();
            assert_eq!(deserialized, stage);
        }
    }
}
