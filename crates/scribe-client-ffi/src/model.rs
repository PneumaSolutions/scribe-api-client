//! These are `uniffi::Record`s and `uniffi::Enum`s: plain data, copied across
//! the boundary rather than held by handle.

use time::OffsetDateTime;

use scribe_client_core::{
    OutputFormat as CoreOutputFormat, SettingsUpdate as CoreSettingsUpdate, Stage as CoreStage,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OutputFormat {
    Html,
    Pdf,
    Epub,
    Daisy,
    Docx,
    Brf,
    Ebraille,
    Mp3,
    OfflineHtml,
    Mobi,
    HtmlStream,
}

impl From<CoreOutputFormat> for OutputFormat {
    fn from(f: CoreOutputFormat) -> Self {
        match f {
            CoreOutputFormat::Html => Self::Html,
            CoreOutputFormat::Pdf => Self::Pdf,
            CoreOutputFormat::Epub => Self::Epub,
            CoreOutputFormat::Daisy => Self::Daisy,
            CoreOutputFormat::Docx => Self::Docx,
            CoreOutputFormat::Brf => Self::Brf,
            CoreOutputFormat::Ebraille => Self::Ebraille,
            CoreOutputFormat::Mp3 => Self::Mp3,
            CoreOutputFormat::OfflineHtml => Self::OfflineHtml,
            CoreOutputFormat::Mobi => Self::Mobi,
            CoreOutputFormat::HtmlStream => Self::HtmlStream,
        }
    }
}

impl From<OutputFormat> for CoreOutputFormat {
    fn from(f: OutputFormat) -> Self {
        match f {
            OutputFormat::Html => Self::Html,
            OutputFormat::Pdf => Self::Pdf,
            OutputFormat::Epub => Self::Epub,
            OutputFormat::Daisy => Self::Daisy,
            OutputFormat::Docx => Self::Docx,
            OutputFormat::Brf => Self::Brf,
            OutputFormat::Ebraille => Self::Ebraille,
            OutputFormat::Mp3 => Self::Mp3,
            OutputFormat::OfflineHtml => Self::OfflineHtml,
            OutputFormat::Mobi => Self::Mobi,
            OutputFormat::HtmlStream => Self::HtmlStream,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Stage {
    Queue,
    Start,
    Convert,
    AddImageDescriptions,
    Complete,
}

impl From<CoreStage> for Stage {
    fn from(s: CoreStage) -> Self {
        match s {
            CoreStage::Queue => Self::Queue,
            CoreStage::Start => Self::Start,
            CoreStage::Convert => Self::Convert,
            CoreStage::AddImageDescriptions => Self::AddImageDescriptions,
            CoreStage::Complete => Self::Complete,
        }
    }
}

/// An OAuth 2.0 token pair. `expires_at_unix_secs` is a Unix timestamp (seconds
/// since epoch) when the access token expires, or `None` if the server didn't
/// report an expiry.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_unix_secs: Option<i64>,
}

impl From<scribe_client_core::TokenSet> for TokenSet {
    fn from(t: scribe_client_core::TokenSet) -> Self {
        TokenSet {
            access_token: t.access_token,
            refresh_token: t.refresh_token,
            expires_at_unix_secs: t.expires_at.map(|dt| dt.unix_timestamp()),
        }
    }
}

impl From<TokenSet> for scribe_client_core::TokenSet {
    fn from(t: TokenSet) -> Self {
        scribe_client_core::TokenSet {
            access_token: t.access_token,
            refresh_token: t.refresh_token,
            expires_at: t.expires_at_unix_secs.map(|secs| {
                OffsetDateTime::from_unix_timestamp(secs).unwrap_or(OffsetDateTime::UNIX_EPOCH)
            }),
        }
    }
}

/// The secrets for a single sign-in. Keep the `verifier` secret; the
/// authorization URL carries the `challenge` and the `state`, and the
/// redirect must bring the same `state` back.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PkceSession {
    pub verifier: String,
    pub challenge: String,
    pub state: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CreatedDocument {
    pub document_id: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Output {
    pub format: OutputFormat,
    pub stage: Stage,
    pub progress: f64,
    pub estimated_time_remaining: Option<i64>,
    pub is_preview: bool,
    pub downloadable: bool,
}

impl From<scribe_client_core::Output> for Output {
    fn from(o: scribe_client_core::Output) -> Self {
        Output {
            format: o.format.into(),
            stage: o.stage.into(),
            progress: o.progress,
            estimated_time_remaining: o.estimated_time_remaining,
            is_preview: o.is_preview,
            downloadable: o.downloadable,
        }
    }
}

/// The result of `download_output()`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Download {
    pub data: Vec<u8>,
    /// The name the server says to save the file under, or `None` if it gave
    /// no usable one.
    pub file_name: Option<String>,
}

impl From<scribe_client_core::Download> for Download {
    fn from(d: scribe_client_core::Download) -> Self {
        Download {
            data: d.data,
            file_name: d.file_name,
        }
    }
}

/// The result of `document_file()`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DocumentFile {
    pub data: Vec<u8>,
    /// The response's `Content-Type`, to tell a web view what the file is.
    pub content_type: Option<String>,
}

impl From<scribe_client_core::DocumentFile> for DocumentFile {
    fn from(f: scribe_client_core::DocumentFile) -> Self {
        DocumentFile {
            data: f.data,
            content_type: f.content_type,
        }
    }
}

/// The result of `list_outputs()`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OutputList {
    pub outputs: Vec<Output>,
    /// The document is a password-protected file that hasn't been unlocked
    /// yet. It has no outputs at all while this is true, so an empty
    /// `outputs` alone doesn't distinguish "locked" from "not started".
    pub is_password_needed: bool,
}

impl From<scribe_client_core::OutputList> for OutputList {
    fn from(l: scribe_client_core::OutputList) -> Self {
        OutputList {
            outputs: l.outputs.into_iter().map(Into::into).collect(),
            is_password_needed: l.is_password_needed,
        }
    }
}

/// The result of `list_documents()`, including the caller's page credit balance.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DocumentList {
    pub documents: Vec<DocumentSummary>,
    pub pages_remaining: Option<i64>,
    /// Whether to put buying pages in front of the user, such as on the home
    /// screen. The server decides; false from a server that predates it.
    pub suggest_buying_pages: bool,
}

/// One row from `list_documents()`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DocumentSummary {
    pub id: String,
    pub title: Option<String>,
    pub page_count: Option<i64>,
    /// ISO 8601 UTC timestamp of when the document was created.
    pub inserted_at: String,
    /// The document is a password-protected file that hasn't been unlocked
    /// yet, so it has no outputs and nothing can be downloaded from it.
    pub is_password_needed: bool,
    pub outputs: Vec<Output>,
}

impl From<scribe_client_core::DocumentSummary> for DocumentSummary {
    fn from(d: scribe_client_core::DocumentSummary) -> Self {
        DocumentSummary {
            id: d.id,
            title: d.title,
            page_count: d.page_count,
            inserted_at: d.inserted_at,
            is_password_needed: d.is_password_needed,
            outputs: d.outputs.into_iter().map(Into::into).collect(),
        }
    }
}

/// One row from `list_trashed_documents()`.
#[derive(Debug, Clone, uniffi::Record)]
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

impl From<scribe_client_core::TrashedDocument> for TrashedDocument {
    fn from(d: scribe_client_core::TrashedDocument) -> Self {
        TrashedDocument {
            id: d.id,
            title: d.title,
            page_count: d.page_count,
            inserted_at: d.inserted_at,
            trashed_at: d.trashed_at,
            permanently_delete_at: d.permanently_delete_at,
        }
    }
}

/// A document's current conversion settings. `dialects_json` and `voices_json`
/// are JSON-serialized because their shape is a flexible server-defined map
/// that the caller can decode with a JSON library.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Settings {
    pub language: Option<String>,
    pub dialects_json: String,
    pub voices_json: String,
    pub tts_gender: Option<String>,
    pub tts_rate: f64,
    pub braille_translation_table: String,
    pub braille_cells_per_line: i64,
    pub braille_split_into_pages: bool,
    pub braille_lines_per_page: i64,
    pub large_print: bool,
    /// The paper large print is laid out on: "letter" or "a4", the server's
    /// guess from the user's country until one is chosen. None from a server
    /// that predates the setting, so an app can hide it.
    pub paper_size: Option<String>,
    /// The code math is brailled in: "nemeth" or "ueb", or an empty string
    /// for the default of the braille's language. None from a server that
    /// predates the setting, so an app can hide it.
    pub braille_math_code: Option<String>,
    pub add_image_descriptions: bool,
    pub math: bool,
    pub notify_when_complete: bool,
}

impl From<scribe_client_core::Settings> for Settings {
    fn from(s: scribe_client_core::Settings) -> Self {
        Settings {
            language: s.language,
            dialects_json: s.dialects.to_string(),
            voices_json: s.voices.to_string(),
            tts_gender: s.tts_gender,
            tts_rate: s.tts_rate,
            braille_translation_table: s.braille_translation_table,
            braille_cells_per_line: s.braille_cells_per_line,
            braille_split_into_pages: s.braille_split_into_pages,
            braille_lines_per_page: s.braille_lines_per_page,
            large_print: s.large_print,
            paper_size: s.paper_size,
            braille_math_code: s.braille_math_code,
            add_image_descriptions: s.add_image_descriptions,
            math: s.math,
            notify_when_complete: s.notify_when_complete,
        }
    }
}

/// A partial update. Only `Some` fields are sent to the server; `None` fields
/// are left unchanged.
#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct SettingsUpdate {
    pub language: Option<String>,
    /// JSON object mapping a language code to its chosen dialect locale, such
    /// as {"en":"en-US"}. The server stores this column as a string, so it goes
    /// out as a JSON *string* even though reads return it already decoded (see
    /// `Settings::dialects_json`). Taking it pre-serialized keeps that
    /// asymmetry in one place instead of spreading it over every caller.
    pub dialects_json: Option<String>,
    /// JSON object mapping a dialect locale to its chosen voice short name,
    /// such as {"en-US":"en-US-AriaNeural"}. Same string-on-write rule as
    /// `dialects_json`.
    pub voices_json: Option<String>,
    pub tts_gender: Option<String>,
    pub tts_rate: Option<f64>,
    pub braille_translation_table: Option<String>,
    pub braille_cells_per_line: Option<i64>,
    pub braille_split_into_pages: Option<bool>,
    pub braille_lines_per_page: Option<i64>,
    pub large_print: Option<bool>,
    /// "letter" or "a4", or an empty string to go back to the server's guess.
    pub paper_size: Option<String>,
    /// "nemeth" or "ueb", or an empty string to go back to the default of
    /// the braille's language.
    pub braille_math_code: Option<String>,
    pub add_image_descriptions: Option<bool>,
    pub math: Option<bool>,
    pub notify_when_complete: Option<bool>,
}

impl From<SettingsUpdate> for CoreSettingsUpdate {
    fn from(u: SettingsUpdate) -> Self {
        CoreSettingsUpdate {
            language: u.language,
            dialects: u.dialects_json.map(serde_json::Value::String),
            voices: u.voices_json.map(serde_json::Value::String),
            tts_gender: u.tts_gender,
            tts_rate: u.tts_rate,
            braille_translation_table: u.braille_translation_table,
            braille_cells_per_line: u.braille_cells_per_line,
            braille_split_into_pages: u.braille_split_into_pages,
            braille_lines_per_page: u.braille_lines_per_page,
            large_print: u.large_print,
            paper_size: u.paper_size,
            braille_math_code: u.braille_math_code,
            add_image_descriptions: u.add_image_descriptions,
            math: u.math,
            notify_when_complete: u.notify_when_complete,
        }
    }
}

/// A user's push-notification preference. One flag today, on purpose —
/// device tokens are per-device, so this is user-scoped, not per-document.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NotificationSettings {
    pub push_notify_when_complete: bool,
}

impl From<scribe_client_core::NotificationSettings> for NotificationSettings {
    fn from(s: scribe_client_core::NotificationSettings) -> Self {
        NotificationSettings {
            push_notify_when_complete: s.push_notify_when_complete,
        }
    }
}

/// The authenticated user's name, email, phone number, and (if the account
/// belongs to a real organization rather than an individual) organization
/// name, for read-only display in the app's Account screen.
#[derive(Debug, Clone, uniffi::Record)]
pub struct AccountInfo {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub email: Option<String>,
    pub phone_number: Option<String>,
    pub organization_name: Option<String>,
}

impl From<scribe_client_core::AccountInfo> for AccountInfo {
    fn from(a: scribe_client_core::AccountInfo) -> Self {
        AccountInfo {
            first_name: a.first_name,
            last_name: a.last_name,
            email: a.email,
            phone_number: a.phone_number,
            organization_name: a.organization_name,
        }
    }
}

/// What the account can spend and what it pays for.
#[derive(Debug, Clone, uniffi::Record)]
pub struct BillingStatus {
    pub pages_remaining: i64,
    /// The active subscription, or `None` if the account has none.
    pub subscription: Option<BillingSubscription>,
    /// The UUID to set as the `appAccountToken` of every App Store purchase,
    /// and the `obfuscatedAccountId` of every Google Play purchase, so the
    /// server credits it to this account and no other.
    pub app_account_token: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct BillingSubscription {
    /// `"app_store"` for a subscription bought in the App Store,
    /// `"google_play"` for one bought through Google Play, and `"web"` for one
    /// bought any other way. An app must not offer to replace a subscription
    /// another store bills.
    pub store: String,
    /// ISO 8601 UTC timestamp of the next renewal, if the server knows it.
    pub renews_at: Option<String>,
}

/// A product on sale in the App Store or Google Play; the store supplies its
/// name and price.
#[derive(Debug, Clone, uniffi::Record)]
pub struct AppStoreProduct {
    /// The product ID to ask the store for.
    pub id: String,
    /// `"page_pack"` or `"subscription"`. Skip any other kind.
    pub kind: String,
    /// The pages a page pack adds, or a subscription adds each billing period.
    pub pages: i64,
}

impl From<scribe_client_core::AppStoreProduct> for AppStoreProduct {
    fn from(p: scribe_client_core::AppStoreProduct) -> Self {
        AppStoreProduct {
            id: p.id,
            kind: p.kind,
            pages: p.pages,
        }
    }
}

impl From<scribe_client_core::BillingStatus> for BillingStatus {
    fn from(b: scribe_client_core::BillingStatus) -> Self {
        BillingStatus {
            pages_remaining: b.pages_remaining,
            subscription: b.subscription.map(|s| BillingSubscription {
                store: s.store,
                renews_at: s.renews_at,
            }),
            app_account_token: b.app_account_token,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Language {
    pub display_name: String,
    pub code: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Dialect {
    pub display_name: String,
    pub locale: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct BrailleTable {
    pub display_name: String,
    pub id: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Voice {
    pub display_name: String,
    pub short_name: String,
    pub has_sample: bool,
}
