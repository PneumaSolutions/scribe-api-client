use std::{collections::HashMap, fs, io, path::PathBuf, sync::Arc, time::Duration};

use bytes::Bytes;
use futures_util::stream;
use reqwest::multipart;
use serde::Deserialize;
use tokio::sync::Mutex;
use url::Url;

use crate::{
    auth::{accept_language, AuthClient, TokenSet},
    channel::DocumentChannel,
    error::ScribeError,
    model::{
        AccountInfo, AppStoreProduct, AppStoreProductsResponse, BillingStatus, BrailleTable,
        BrailleTablesResponse, CreatedDocument, Dialect, DialectsResponse, DocumentList,
        DocumentListResponse, DocumentSummary, Download, Language, LanguagesResponse,
        NotificationSettings, OutputFormat, OutputList, OutputListResponse, Settings,
        SettingsUpdate, TrashedDocument, TrashedDocumentListResponse, Voice, VoicesResponse,
    },
};

/// How early to proactively refresh a token before it actually expires.
/// 5 minutes gives enough headroom for slow mobile networks and cold starts.
const REFRESH_SKEW: Duration = Duration::from_secs(300);

/// What to create a document from.
pub enum DocumentSource {
    /// Upload file bytes directly.
    File { file_name: String, bytes: Vec<u8> },
    /// Upload a file from disk, under its own name. It is read as it is sent,
    /// so even a 500 MB upload never sits in memory whole.
    Path(PathBuf),
    /// Have the server fetch the document from a URL.
    Url(String),
}

/// A [`DocumentSource`] ready to be sent, perhaps twice: a request refused
/// for an expired token is sent again, so its body must be made again too.
enum Upload {
    Bytes {
        file_name: String,
        bytes: Bytes,
    },
    Path {
        file_name: String,
        path: PathBuf,
        len: u64,
    },
    Url(String),
}

impl Upload {
    fn new(source: DocumentSource) -> Result<Self, ScribeError> {
        Ok(match source {
            DocumentSource::File { file_name, bytes } => Upload::Bytes {
                file_name,
                bytes: Bytes::from(bytes),
            },
            DocumentSource::Path(path) => {
                let len = fs::metadata(&path)?.len();
                let file_name = path
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                Upload::Path {
                    file_name,
                    path,
                    len,
                }
            }
            DocumentSource::Url(url) => Upload::Url(url),
        })
    }

    fn form(&self) -> multipart::Form {
        match self {
            // `Bytes` is shared, not copied, each time the body is made.
            Upload::Bytes { file_name, bytes } => multipart::Form::new().part(
                "document[file]",
                multipart::Part::stream_with_length(bytes.clone(), bytes.len() as u64)
                    .file_name(file_name.clone()),
            ),
            Upload::Path {
                file_name,
                path,
                len,
            } => multipart::Form::new().part(
                "document[file]",
                multipart::Part::stream_with_length(file_body(path), *len)
                    .file_name(file_name.clone()),
            ),
            Upload::Url(url) => multipart::Form::new().text("document[url]", url.clone()),
        }
    }
}

/// The file at `path`, read a piece at a time as the request is sent. A file
/// that can no longer be opened fails the request with that error.
fn file_body(path: &PathBuf) -> reqwest::Body {
    match fs::File::open(path) {
        Ok(file) => reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(
            tokio::fs::File::from_std(file),
        )),
        Err(error) => {
            reqwest::Body::wrap_stream(stream::once(async move { Err::<Bytes, io::Error>(error) }))
        }
    }
}

#[derive(Debug, Deserialize)]
struct ApiErrorResponse {
    error: ApiErrorBody,
}

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    code: String,
    #[serde(default)]
    message: Option<String>,
}

/// A client for the document-conversion endpoints
/// (`/api/documents*`). Holds a [`TokenSet`] and refreshes it
/// automatically as needed, so construct one [`AuthClient`]/[`ScribeClient`]
/// pair per authenticated user session and reuse it across requests.
/// Path of the web page where a user requests, or cancels, deletion of their own
/// account.
///
/// It is under `/settings`, not at a top-level `/delete_account`. Reach it through [`ScribeClient::delete_account_url`] so the
/// browser arrives already signed in. The same page starts a deletion and cancels
/// a pending one, so one path serves both.
pub const DELETE_ACCOUNT_PATH: &str = "/settings/delete_account";

pub struct ScribeClient {
    http: reqwest::Client,
    base_url: Url,
    auth: AuthClient,
    tokens: Arc<Mutex<TokenSet>>,
    locale: Option<String>,
}

impl ScribeClient {
    pub fn new(
        http: reqwest::Client,
        base_url: Url,
        client_id: impl Into<String>,
        tokens: TokenSet,
    ) -> Self {
        let auth = AuthClient::new(http.clone(), base_url.clone(), client_id);
        ScribeClient {
            http,
            base_url,
            auth,
            tokens: Arc::new(Mutex::new(tokens)),
            locale: None,
        }
    }

    /// Asks the server for everything it writes in `locale`, a language tag
    /// such as `de` or `pt-BR`, usually the language the app's own interface
    /// is in: error messages, the names of languages, voices and braille
    /// tables, document channel errors, the image descriptions in
    /// conversions started on a [`DocumentChannel`], and the pushes sent to a
    /// device registered with [`Self::register_device`]. Without one, the
    /// server uses the account's language, or English.
    #[must_use]
    pub fn with_locale(mut self, locale: impl Into<String>) -> Self {
        let locale = locale.into();
        self.auth = self.auth.with_locale(locale.clone());
        self.locale = Some(locale);
        self
    }

    /// The current access token, refreshing first if it's missing or about
    /// to expire and a refresh token is available.
    async fn access_token(&self) -> Result<String, ScribeError> {
        let mut tokens = self.tokens.lock().await;
        if tokens.needs_refresh(REFRESH_SKEW) {
            if let Some(refresh_token) = tokens.refresh_token.clone() {
                *tokens = self.auth.refresh(&refresh_token).await?;
            }
        }
        Ok(tokens.access_token.clone())
    }

    /// Returns a snapshot of the current token set. Useful for persisting
    /// the session after the client has auto-refreshed it.
    pub async fn current_tokens(&self) -> TokenSet {
        self.tokens.lock().await.clone()
    }

    /// Force-refreshes and replaces the current token set. Also used after
    /// a request unexpectedly comes back `401` even though our local
    /// expiry tracking thought the token was still good.
    async fn force_refresh(&self) -> Result<String, ScribeError> {
        let mut tokens = self.tokens.lock().await;
        let refresh_token =
            tokens
                .refresh_token
                .clone()
                .ok_or_else(|| ScribeError::InvalidGrant {
                    message: "Your session has expired. Please sign in again.".to_string(),
                })?;
        *tokens = self.auth.refresh(&refresh_token).await?;
        Ok(tokens.access_token.clone())
    }

    /// Creates a document from `source`.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] if the request
    /// fails or the server rejects it.
    /// `password` unlocks a password-protected source file. Supplying it up
    /// front saves a round trip when the caller already knows the document
    /// is protected; otherwise leave it `None` and handle the
    /// `password_required` signal on the document channel.
    pub async fn create_document(
        &self,
        source: DocumentSource,
        password: Option<&str>,
    ) -> Result<CreatedDocument, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/documents");
        let upload = Upload::new(source)?;
        self.with_auth_retry(|token| {
            let form = upload.form();
            let form = match password {
                Some(password) => form.text("document[password]", password.to_string()),
                None => form,
            };
            self.http
                .post(url.clone())
                .bearer_auth(token)
                .multipart(form)
        })
        .await
    }

    /// Lists every document owned by the current user, each with its
    /// outputs embedded (so this alone is enough to show a document list
    /// with per-document conversion status, no follow-up `list_outputs`
    /// calls needed).
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn list_documents(&self) -> Result<DocumentList, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/documents");

        let response: DocumentListResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;

        Ok(DocumentList {
            documents: response.documents,
            pages_remaining: response.pages_remaining,
            suggest_buying_pages: response.suggest_buying_pages,
        })
    }

    /// Moves a document to the trash. It's permanently deleted 7 days later,
    /// or sooner per the owner's org retention policy, unless recovered
    /// first with [`recover_document`](Self::recover_document).
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller, or
    /// [`ScribeError::Http`]/[`ScribeError::Api`] on other request failures.
    pub async fn trash_document(&self, document_id: &str) -> Result<(), ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}/trash"));
        self.with_auth_retry_raw(|token| self.http.post(url.clone()).bearer_auth(token))
            .await?;
        Ok(())
    }

    /// Permanently deletes a document and all of its outputs. The document
    /// must already be in the trash (see
    /// [`trash_document`](Self::trash_document)).
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller,
    /// [`ScribeError::NotTrashed`] if it hasn't been moved to the trash yet,
    /// or [`ScribeError::Http`]/[`ScribeError::Api`] on other request
    /// failures.
    pub async fn delete_document_permanently(&self, document_id: &str) -> Result<(), ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}"));
        self.with_auth_retry_raw(|token| self.http.delete(url.clone()).bearer_auth(token))
            .await?;
        Ok(())
    }

    /// Restores a trashed document, clearing its trash state.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller, or
    /// [`ScribeError::Http`]/[`ScribeError::Api`] on other request failures.
    pub async fn recover_document(&self, document_id: &str) -> Result<(), ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}/recover"));
        self.with_auth_retry_raw(|token| self.http.post(url.clone()).bearer_auth(token))
            .await?;
        Ok(())
    }

    /// Lists the caller's trashed documents, most recently trashed first.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn list_trashed_documents(&self) -> Result<Vec<TrashedDocument>, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/documents/trash");
        let response: TrashedDocumentListResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        Ok(response.documents)
    }

    /// Submits a document for human review, attaching `comment` as the
    /// reason / description of the problem.
    pub async fn submit_document_feedback(
        &self,
        document_id: &str,
        comment: &str,
    ) -> Result<(), ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}/feedback"));
        let body = serde_json::json!({ "comment": comment });
        self.with_auth_retry_raw(|token| {
            self.http.post(url.clone()).bearer_auth(token).json(&body)
        })
        .await?;
        Ok(())
    }

    /// Opens a real-time channel for `document_id`, subscribing to
    /// progress on whatever formats are already in progress (or their
    /// incomplete parent formats) and allowing new conversions to be
    /// started with [`DocumentChannel::start_conversion`]. This is the
    /// only way to start a conversion for a format other than the
    /// `html_stream` preview `create_document` already starts — it's no
    /// longer possible over plain REST, so the server can guarantee it's
    /// subscribed to whatever it just started converting.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller, or
    /// [`ScribeError::WebSocket`] if the connection fails.
    pub async fn open_document_channel(
        &self,
        document_id: &str,
    ) -> Result<DocumentChannel, ScribeError> {
        let token = self.access_token().await?;
        match self.connect_ws_channel(document_id, &token).await {
            // WebSocket handshake failure likely means the token was rejected
            // (the server answers 403 when it refuses the token).
            // Retry once with a force-refreshed token before giving up.
            Err(ScribeError::WebSocket(_)) => {
                let token = self.force_refresh().await?;
                self.connect_ws_channel(document_id, &token).await
            }
            other => other,
        }
    }

    async fn connect_ws_channel(
        &self,
        document_id: &str,
        token: &str,
    ) -> Result<DocumentChannel, ScribeError> {
        let mut url = self.base_url.clone();
        let ws_scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(ws_scheme)
            .map_err(|()| ScribeError::Channel {
                message: "Something went wrong. Please try again.".to_string(),
            })?;
        url.set_path("/socket/websocket");
        url.query_pairs_mut()
            .append_pair("vsn", "2.0.0")
            .append_pair("token", token);
        // Phoenix doesn't hand the socket the upgrade's Accept-Language, so
        // the language goes along as a connect parameter instead.
        if let Some(locale) = &self.locale {
            url.query_pairs_mut().append_pair("locale", locale);
        }
        let (ws, _response) = tokio_tungstenite::connect_async(url.as_str())
            .await
            .map_err(|e| ScribeError::WebSocket(Box::new(e)))?;
        DocumentChannel::join(ws, document_id).await
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller, or
    /// [`ScribeError::Http`]/[`ScribeError::Api`] on other request failures.
    pub async fn list_outputs(&self, document_id: &str) -> Result<OutputList, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}/outputs"));
        let response: OutputListResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        Ok(OutputList {
            outputs: response.outputs,
            is_password_needed: response.is_password_needed,
        })
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::ConversionNotComplete`] if that format hasn't
    /// finished converting yet, [`ScribeError::NotFound`]/[`ScribeError::Forbidden`]
    /// if the document doesn't exist or isn't owned by the caller, or
    /// [`ScribeError::Http`]/[`ScribeError::Api`] on other request failures.
    pub async fn download_output(
        &self,
        document_id: &str,
        format: OutputFormat,
    ) -> Result<Download, ScribeError> {
        self.download_output_with_progress(document_id, format, |_, _| {})
            .await
    }

    /// The document as a page to read, for a web view: the finished HTML
    /// output, or failing that the finished `html_stream`'s chunks as one
    /// page. Its `<base href>` is [`reading_view_files_path`], a path with
    /// no host, and its images are relative to it: a web view can't send
    /// the token they need, so load each through
    /// [`document_file`](Self::document_file), for example from a custom
    /// URL scheme the page is loaded under.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::ConversionNotComplete`] while the document is
    /// still converting to HTML, [`ScribeError::NotFound`] if it never was,
    /// [`ScribeError::Forbidden`] if it isn't the caller's, or
    /// [`ScribeError::Http`]/[`ScribeError::Api`] on other request failures.
    pub async fn reading_view(&self, document_id: &str) -> Result<String, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}/reading_view"));
        Ok(self
            .with_auth_retry_raw(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?
            .text()
            .await?)
    }

    /// One of a document's stored files, by `path` relative to
    /// [`reading_view_files_path`]: a URL path, percent-encoded as it is in
    /// the page, such as `images/a%20b.png`. The server redirects to storage,
    /// which this follows without the token.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`] for a file that isn't stored, or a
    /// path with an empty, `.` or `..` segment, which could leave the
    /// document's folder for another API route; otherwise as
    /// [`reading_view`](Self::reading_view).
    pub async fn document_file(
        &self,
        document_id: &str,
        path: &str,
    ) -> Result<crate::model::DocumentFile, ScribeError> {
        if !is_relative_file_path(path) {
            return Err(ScribeError::NotFound {
                message: format!("{path:?} isn't a file of the document."),
            });
        }
        let mut url = self.base_url.clone();
        url.set_path(&format!("{}{path}", reading_view_files_path(document_id)));
        let response = self
            .with_auth_retry_raw(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let data = response.bytes().await?.to_vec();
        Ok(crate::model::DocumentFile { data, content_type })
    }

    /// Where the file can be fetched from directly, when the server answers
    /// with a redirect rather than the bytes.
    ///
    /// The API redirects to storage by default, and that URL carries a real
    /// `Content-Length` and accepts range requests, which is what a media
    /// player needs to start before the whole file has arrived and to seek
    /// afterwards. `None` means this server sends the file itself, so the
    /// caller has to download it first.
    ///
    /// # Errors
    ///
    /// The same as [`download_output`](Self::download_output).
    pub async fn download_url(
        &self,
        document_id: &str,
        format: OutputFormat,
    ) -> Result<Option<String>, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!(
            "/api/documents/{document_id}/outputs/{}/download",
            format.as_str()
        ));
        // Its own client: the shared one follows redirects, which would fetch
        // the whole file here instead of reporting where it lives.
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;

        let request = |token: &str| self.localized(client.get(url.clone()).bearer_auth(token));
        let token = self.access_token().await?;
        let mut response = request(&token).send().await?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            let token = self.force_refresh().await?;
            response = request(&token).send().await?;
        }

        if response.status().is_redirection() {
            return Ok(response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string));
        }
        // Not a redirect: either this server streams the file itself, or
        // something is wrong and the body says what.
        response.error_for_status_or_json_error().await?;
        Ok(None)
    }

    /// As [`download_output`](Self::download_output), reporting bytes received
    /// as they arrive: `(downloaded, total)`, where `total` is `None` when the
    /// server doesn't say how big the file is.
    ///
    /// Audio of a long document is tens of megabytes, and the whole download
    /// used to be one silent wait.
    ///
    /// # Errors
    ///
    /// The same as [`download_output`](Self::download_output).
    pub async fn download_output_with_progress<F>(
        &self,
        document_id: &str,
        format: OutputFormat,
        mut on_progress: F,
    ) -> Result<Download, ScribeError>
    where
        F: FnMut(u64, Option<u64>) + Send,
    {
        let mut url = self.base_url.clone();
        url.set_path(&format!(
            "/api/documents/{document_id}/outputs/{}/download",
            format.as_str()
        ));
        let mut response = self
            .with_auth_retry_raw(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        let file_name = response
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok())
            .and_then(content_disposition_file_name);
        let total = response_total_bytes(&response);

        let mut data: Vec<u8> = Vec::with_capacity(total.unwrap_or(0) as usize);
        on_progress(0, total);
        while let Some(chunk) = response.chunk().await? {
            data.extend_from_slice(&chunk);
            on_progress(data.len() as u64, total);
        }
        Ok(Download { data, file_name })
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller, or
    /// [`ScribeError::Http`]/[`ScribeError::Api`] on other request failures.
    pub async fn get_settings(&self, document_id: &str) -> Result<Settings, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}/settings"));
        self.with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller, or
    /// [`ScribeError::Http`]/[`ScribeError::Api`] on other request failures
    /// (including validation errors on the settings themselves).
    pub async fn update_settings(
        &self,
        document_id: &str,
        update: &SettingsUpdate,
    ) -> Result<Settings, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}/settings"));
        let body = serde_json::json!({ "settings": update });
        self.with_auth_retry(|token| self.http.patch(url.clone()).bearer_auth(token).json(&body))
            .await
    }

    /// Changes a document's title.
    ///
    /// Titles start life as the uploaded file name, which for a photo or a
    /// share-sheet import is something like "IMG_6746783276432", so this is how
    /// a caller fixes one after the fact. Returns the document as the list
    /// endpoint describes it, so a caller can refresh its row from the result.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller, or
    /// [`ScribeError::Api`] if the title is rejected (it may not be blank and
    /// is capped at 255 characters).
    pub async fn rename_document(
        &self,
        document_id: &str,
        title: &str,
    ) -> Result<DocumentSummary, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/documents/{document_id}"));
        let body = serde_json::json!({ "document": { "title": title } });
        self.with_auth_retry(|token| self.http.patch(url.clone()).bearer_auth(token).json(&body))
            .await
    }

    /// A URL that signs the system browser in as this client's user, then lands
    /// on `return_to_path`.
    ///
    /// The app and the browser do not share a session, so a bare link to a
    /// settings page would greet the user with a login form. This hands the
    /// app's access token to `/auth/browser_from_oauth`, which trades it for a
    /// browser session and redirects.
    ///
    /// Refreshes the token first when it is near expiry. The server rejects a
    /// stale one with a "Failed to log in" page, and that is the page the user
    /// would land on.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::InvalidGrant`] if the token has expired and cannot
    /// be refreshed, or [`ScribeError::Http`] if the refresh request fails.
    pub async fn browser_entry_url(&self, return_to_path: &str) -> Result<String, ScribeError> {
        let token = self.access_token().await?;
        let state = serde_json::json!({ "return_to": return_to_path }).to_string();
        let mut url = self.base_url.clone();
        url.set_path("/auth/browser_from_oauth");
        url.query_pairs_mut()
            .append_pair("token", &token)
            .append_pair("state", &state);
        Ok(url.into())
    }

    /// The account-deletion page, signed in, for an app that lets users
    /// start deleting their account from inside it.
    ///
    /// # Errors
    ///
    /// As for [`ScribeClient::browser_entry_url`].
    pub async fn delete_account_url(&self) -> Result<String, ScribeError> {
        self.browser_entry_url(DELETE_ACCOUNT_PATH).await
    }

    /// The caller's default conversion settings, which every new document's
    /// settings are seeded from.
    ///
    /// Account-scoped, so there is no id: a user has exactly one set, and the
    /// server creates it on first read rather than returning a 404.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn default_settings(&self) -> Result<Settings, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/document_settings");
        self.with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await
    }

    /// Updates the caller's default conversion settings. Partial: fields left
    /// `None` on `update` are not sent, so they keep their current value.
    ///
    /// Changing these does not touch documents that already exist.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure,
    /// including validation errors on the settings themselves.
    pub async fn update_default_settings(
        &self,
        update: &SettingsUpdate,
    ) -> Result<Settings, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/document_settings");
        let body = serde_json::json!({ "settings": update });
        self.with_auth_retry(|token| self.http.patch(url.clone()).bearer_auth(token).json(&body))
            .await
    }

    /// Registers `token` (the hex-encoded APNs device token) so the server
    /// can send this device push notifications. Registration is an upsert —
    /// re-registering the same token re-points it at the current user (e.g.
    /// after signing out and into a different account on the same device).
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn register_device(&self, token: &str, platform: &str) -> Result<(), ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/devices");
        let body = serde_json::json!({ "token": token, "platform": platform });
        self.with_auth_retry_raw(|token| {
            self.http.post(url.clone()).bearer_auth(token).json(&body)
        })
        .await?;
        Ok(())
    }

    /// Unregisters `token`, e.g. on sign-out, so this device stops receiving push.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn unregister_device(&self, token: &str) -> Result<(), ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path(&format!("/api/devices/{token}"));
        self.with_auth_retry_raw(|t| self.http.delete(url.clone()).bearer_auth(t))
            .await?;
        Ok(())
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn get_notification_settings(&self) -> Result<NotificationSettings, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/notification_settings");
        self.with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn update_notification_settings(
        &self,
        push_notify_when_complete: bool,
    ) -> Result<NotificationSettings, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/notification_settings");
        let body = serde_json::json!({ "push_notify_when_complete": push_notify_when_complete });
        self.with_auth_retry(|token| self.http.patch(url.clone()).bearer_auth(token).json(&body))
            .await
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn get_account_info(&self) -> Result<AccountInfo, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/account_info");
        self.with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await
    }

    /// The pages the account has left and its active subscription, if any.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn billing(&self) -> Result<BillingStatus, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/billing");
        self.with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await
    }

    /// Lists the App Store products on sale, in the order to show them.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn app_store_products(&self) -> Result<Vec<AppStoreProduct>, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/app_store/products");
        let response: AppStoreProductsResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        Ok(response.products)
    }

    /// Credits a completed App Store purchase to the account. `signed_transaction`
    /// is `Transaction.jwsRepresentation` from `StoreKit` 2. Reporting the same
    /// transaction again is harmless, so finish the transaction in `StoreKit`
    /// only once this succeeds. Returns the billing status afterwards.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Api`] with code `other_account` if the purchase
    /// was made while signed in to a different Scribe account, or
    /// `invalid_transaction` if the server couldn't verify it.
    pub async fn submit_app_store_transaction(
        &self,
        signed_transaction: &str,
    ) -> Result<BillingStatus, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/app_store/transactions");
        let body = serde_json::json!({ "signed_transaction": signed_transaction });
        self.with_auth_retry(|token| self.http.post(url.clone()).bearer_auth(token).json(&body))
            .await
    }

    /// Lists the Google Play products on sale, in the order to show them.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn google_play_products(&self) -> Result<Vec<AppStoreProduct>, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/google_play/products");
        let response: AppStoreProductsResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        Ok(response.products)
    }

    /// Credits a completed Google Play purchase to the account. `product_id`
    /// and `purchase_token` come from the Play Billing Library's `Purchase`.
    /// The server checks the purchase with Google, then acknowledges it, or
    /// consumes it if it's a page pack. Reporting the same purchase again is
    /// harmless, so acknowledge or consume it in the app only once this
    /// succeeds. Returns the billing status afterwards.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::Api`] with code `other_account` if the purchase
    /// was made while signed in to a different Scribe account,
    /// `invalid_transaction` if Google doesn't confirm it, or
    /// `store_unavailable` if the server couldn't reach Google, when trying
    /// again later may work.
    pub async fn submit_google_play_purchase(
        &self,
        product_id: &str,
        purchase_token: &str,
    ) -> Result<BillingStatus, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/google_play/purchases");
        let body = serde_json::json!({
            "product_id": product_id,
            "purchase_token": purchase_token,
        });
        self.with_auth_retry(|token| self.http.post(url.clone()).bearer_auth(token).json(&body))
            .await
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn languages(&self) -> Result<Vec<Language>, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/settings/languages");
        let response: LanguagesResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        Ok(response.languages)
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn dialects(&self) -> Result<HashMap<String, Vec<Dialect>>, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/settings/dialects");
        let response: DialectsResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        Ok(response.dialects)
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn braille_tables(&self) -> Result<Vec<BrailleTable>, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/settings/braille_tables");
        let response: BrailleTablesResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        Ok(response.braille_tables)
    }

    /// # Errors
    ///
    /// Returns [`ScribeError::Http`]/[`ScribeError::Api`] on request failure.
    pub async fn voices(&self) -> Result<HashMap<String, Vec<Voice>>, ScribeError> {
        let mut url = self.base_url.clone();
        url.set_path("/api/settings/voices");
        let response: VoicesResponse = self
            .with_auth_retry(|token| self.http.get(url.clone()).bearer_auth(token))
            .await?;
        Ok(response.voices)
    }

    /// Where the sample of a voice can be played from: an MP3 that needs no
    /// token, so it can go straight to a media player, which can start it
    /// before the whole file has arrived. `short_name` is a voice's short
    /// name from [`voices`](Self::voices); only voices whose `has_sample`
    /// is true have one.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`] if `short_name` can't be a voice's
    /// name (it may only have letters, digits and `-`).
    pub fn voice_sample_url(&self, short_name: &str) -> Result<String, ScribeError> {
        Ok(self.voice_sample_location(short_name)?.into())
    }

    /// The sample of a voice, as MP3 bytes. See
    /// [`voice_sample_url`](Self::voice_sample_url), which a player can
    /// stream instead.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`] if the voice has no sample, or
    /// [`ScribeError::Http`]/[`ScribeError::Api`] on other request failures.
    pub async fn voice_sample(&self, short_name: &str) -> Result<Vec<u8>, ScribeError> {
        let url = self.voice_sample_location(short_name)?;
        let response = self.http.get(url).send().await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(no_sample(short_name));
        }
        let response = response.error_for_status_or_json_error().await?;
        Ok(response.bytes().await?.to_vec())
    }

    fn voice_sample_location(&self, short_name: &str) -> Result<Url, ScribeError> {
        let is_name = !short_name.is_empty()
            && short_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !is_name {
            return Err(no_sample(short_name));
        }
        let mut url = self.base_url.clone();
        url.set_path(&format!("/sounds/tts-samples/{short_name}.mp3"));
        url.set_query(None);
        Ok(url)
    }

    /// Sends a request built by `build`, retrying once with a
    /// force-refreshed token if the server returns `401`. Returns the
    /// validated response for callers that need to read the body themselves.
    async fn with_auth_retry_raw<F>(&self, build: F) -> Result<reqwest::Response, ScribeError>
    where
        F: Fn(&str) -> reqwest::RequestBuilder,
    {
        let token = self.access_token().await?;
        let response = self.localized(build(&token)).send().await?;
        let response = if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            let token = self.force_refresh().await?;
            self.localized(build(&token)).send().await?
        } else {
            response
        };
        response.error_for_status_or_json_error().await
    }

    /// The headers every API request carries: the user's language, and the
    /// output formats this client knows, without which the server lists only
    /// the formats there were before eBraille.
    fn localized(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        accept_language(request, self.locale.as_deref())
            .header("scribe-output-formats", OutputFormat::known_list())
    }

    /// Like [`with_auth_retry_raw`] but deserializes the response body as JSON.
    async fn with_auth_retry<T, F>(&self, build: F) -> Result<T, ScribeError>
    where
        T: serde::de::DeserializeOwned,
        F: Fn(&str) -> reqwest::RequestBuilder,
    {
        self.with_auth_retry_raw(build)
            .await?
            .json()
            .await
            .map_err(Into::into)
    }
}

/// The path a document's [`reading_view`](ScribeClient::reading_view)
/// gives as its `<base href>`, with a trailing slash.
#[must_use]
pub fn reading_view_files_path(document_id: &str) -> String {
    format!("/api/documents/{document_id}/files/")
}

/// Whether `path` names a file under the document's folder: no empty, `.`
/// or `..` segment, even percent-encoded, and no encoded slash.
fn is_relative_file_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| {
            let decoded = percent_encoding::percent_decode_str(segment).decode_utf8_lossy();
            !matches!(&*decoded, "" | "." | "..") && !decoded.contains(['/', '\\', '?', '#'])
        })
}

fn no_sample(short_name: &str) -> ScribeError {
    ScribeError::NotFound {
        message: format!("There's no sample of the voice {short_name:?}."),
    }
}

/// Small helper trait so response-status handling reads the same way at every call site.
/// How many bytes the body will be, if the server says.
///
/// A download streamed from object storage goes out chunked, which has no
/// `Content-Length`, so the API repeats the size it already knows in a header
/// of its own. Without either, the caller only learns the total at the end.
fn response_total_bytes(response: &reqwest::Response) -> Option<u64> {
    response.content_length().or_else(|| {
        response
            .headers()
            .get("x-scribe-content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse().ok())
    })
}

/// The file name in a `Content-Disposition` header. Prefers the UTF-8
/// `filename*` (RFC 6266) over the ASCII-only `filename` fallback, and keeps
/// only the last path component so a name can never point outside the folder
/// it is saved in.
fn content_disposition_file_name(header: &str) -> Option<String> {
    let mut fallback = None;
    let mut extended = None;
    for param in header.split(';').map(str::trim) {
        if let Some(value) = param.strip_prefix("filename*=") {
            // `charset'language'value`. The server always sends UTF-8, and
            // its value keeps a literal "+", so this must not be decoded as a
            // form, which would turn it into a space.
            let mut parts = value.splitn(3, '\'');
            if let (Some(charset), Some(_), Some(encoded)) =
                (parts.next(), parts.next(), parts.next())
            {
                if charset.eq_ignore_ascii_case("utf-8") {
                    extended = percent_encoding::percent_decode_str(encoded)
                        .decode_utf8()
                        .ok()
                        .map(|name| name.into_owned());
                }
            }
        } else if let Some(value) = param.strip_prefix("filename=") {
            fallback = Some(value.trim_matches('"').to_string());
        }
    }
    extended
        .or(fallback)
        .and_then(|name| name.rsplit(['/', '\\']).next().map(str::to_string))
        .filter(|name| !name.is_empty())
}

trait ResponseExt {
    async fn error_for_status_or_json_error(self) -> Result<reqwest::Response, ScribeError>;
}

impl ResponseExt for reqwest::Response {
    async fn error_for_status_or_json_error(self) -> Result<reqwest::Response, ScribeError> {
        let status = self.status();
        if status.is_success() {
            return Ok(self);
        }
        let text = self.text().await.unwrap_or_default();
        // A parse failure here means the body wasn't our JSON envelope at
        // all (an HTML error page, a proxy's plain-text response, etc.) —
        // never surface that raw text, fall back to a generic message.
        let Ok(body) = serde_json::from_str::<ApiErrorResponse>(&text) else {
            return Err(ScribeError::Api {
                status: status.as_u16(),
                code: "server_error".to_string(),
                message: "Something went wrong. Please try again.".to_string(),
            });
        };
        let message = body
            .error
            .message
            .unwrap_or_else(|| "Something went wrong. Please try again.".to_string());
        Err(match body.error.code.as_str() {
            "not_found" => ScribeError::NotFound { message },
            "forbidden" => ScribeError::Forbidden { message },
            "not_trashed" => ScribeError::NotTrashed { message },
            "conversion_not_complete" => ScribeError::ConversionNotComplete { message },
            _ => ScribeError::Api {
                status: status.as_u16(),
                code: body.error.code,
                message,
            },
        })
    }
}
