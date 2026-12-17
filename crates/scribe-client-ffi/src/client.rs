use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use scribe_client_core::{DocumentSource, ScribeClient, SettingsUpdate as CoreSettingsUpdate};

use crate::{
    http_client, parse_url, runtime, AccountInfo, AppStoreProduct, BillingStatus, BrailleTable,
    CreatedDocument, Dialect, DocumentList, DocumentSummary, Download, FfiDocumentChannel,
    Language, NotificationSettings, OutputFormat, OutputList, ScribeError, Settings,
    SettingsUpdate, TokenSet, TrashedDocument, Voice,
};

/// A client for the document-conversion endpoints. Holds a token set and
/// refreshes it automatically. Call [`FfiScribeClient::current_tokens`] after
/// any operation to persist the potentially-refreshed token set.
#[derive(uniffi::Object)]
pub struct FfiScribeClient {
    inner: ScribeClient,
}

/// How often a download reports its progress at most.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// Told how a download is getting on, from the thread doing the downloading.
#[uniffi::export(with_foreign)]
pub trait DownloadProgress: Send + Sync {
    /// `total` is `None` when the server never said how big the file is.
    fn on_progress(&self, downloaded: u64, total: Option<u64>);
}

#[uniffi::export]
impl FfiScribeClient {
    /// `locale` is the language tag the app's interface is in, such as `de`
    /// or `pt-BR`, which the server then writes its messages, image
    /// descriptions and pushes in. Without one, it uses the account's
    /// language, or English.
    #[uniffi::constructor(default(locale = None))]
    pub fn new(
        base_url: String,
        client_id: String,
        tokens: TokenSet,
        locale: Option<String>,
    ) -> Result<Arc<Self>, ScribeError> {
        let base_url = parse_url(&base_url)?;
        let http = http_client();
        let core_tokens: scribe_client_core::TokenSet = tokens.into();
        let mut inner = ScribeClient::new(http, base_url, client_id, core_tokens);
        if let Some(locale) = locale {
            inner = inner.with_locale(locale);
        }
        Ok(Arc::new(FfiScribeClient { inner }))
    }

    /// Returns the current token set, including any access token that was
    /// auto-refreshed since construction. Persist this after each operation.
    pub fn current_tokens(&self) -> TokenSet {
        runtime().block_on(self.inner.current_tokens()).into()
    }

    /// `password` unlocks a password-protected source file. Supply it when
    /// the caller already knows the file is protected; otherwise leave it
    /// unset and handle `ChannelEvent::PasswordRequired` on the document
    /// channel.
    #[uniffi::method(default(password = None))]
    pub fn create_document_from_file(
        &self,
        file_name: String,
        bytes: Vec<u8>,
        password: Option<String>,
    ) -> Result<CreatedDocument, ScribeError> {
        let source = DocumentSource::File { file_name, bytes };
        runtime()
            .block_on(self.inner.create_document(source, password.as_deref()))
            .map(|d| CreatedDocument {
                document_id: d.document_id,
            })
            .map_err(Into::into)
    }

    #[uniffi::method(default(password = None))]
    pub fn create_document_from_url(
        &self,
        url: String,
        password: Option<String>,
    ) -> Result<CreatedDocument, ScribeError> {
        let source = DocumentSource::Url(url);
        runtime()
            .block_on(self.inner.create_document(source, password.as_deref()))
            .map(|d| CreatedDocument {
                document_id: d.document_id,
            })
            .map_err(Into::into)
    }

    pub fn list_documents(&self) -> Result<DocumentList, ScribeError> {
        runtime()
            .block_on(self.inner.list_documents())
            .map(|dl| DocumentList {
                documents: dl.documents.into_iter().map(Into::into).collect(),
                pages_remaining: dl.pages_remaining,
                suggest_buying_pages: dl.suggest_buying_pages,
            })
            .map_err(Into::into)
    }

    /// Moves a document to the trash. It's permanently deleted 7 days
    /// later, or sooner per the owner's org retention policy, unless
    /// recovered first with `recover_document`.
    pub fn trash_document(&self, document_id: String) -> Result<(), ScribeError> {
        runtime()
            .block_on(self.inner.trash_document(&document_id))
            .map_err(Into::into)
    }

    /// Permanently deletes a document and all of its outputs. The document
    /// must already be in the trash (see `trash_document`).
    pub fn delete_document_permanently(&self, document_id: String) -> Result<(), ScribeError> {
        runtime()
            .block_on(self.inner.delete_document_permanently(&document_id))
            .map_err(Into::into)
    }

    /// Restores a trashed document, clearing its trash state.
    pub fn recover_document(&self, document_id: String) -> Result<(), ScribeError> {
        runtime()
            .block_on(self.inner.recover_document(&document_id))
            .map_err(Into::into)
    }

    /// Lists the caller's trashed documents, most recently trashed first.
    pub fn list_trashed_documents(&self) -> Result<Vec<TrashedDocument>, ScribeError> {
        runtime()
            .block_on(self.inner.list_trashed_documents())
            .map(|documents| documents.into_iter().map(Into::into).collect())
            .map_err(Into::into)
    }

    pub fn submit_document_feedback(
        &self,
        document_id: String,
        comment: String,
    ) -> Result<(), ScribeError> {
        runtime()
            .block_on(self.inner.submit_document_feedback(&document_id, &comment))
            .map_err(Into::into)
    }

    /// Opens a real-time channel for `document_id`. This is the only way
    /// to start converting a format other than the `html_stream` preview
    /// that document creation already starts.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::NotFound`]/[`ScribeError::Forbidden`] if the
    /// document doesn't exist or isn't owned by the caller, or an error if
    /// the connection fails.
    pub fn open_document_channel(
        &self,
        document_id: String,
    ) -> Result<Arc<FfiDocumentChannel>, ScribeError> {
        runtime()
            .block_on(self.inner.open_document_channel(&document_id))
            .map(|inner| Arc::new(FfiDocumentChannel::new(inner)))
            .map_err(Into::into)
    }

    pub fn list_outputs(&self, document_id: String) -> Result<OutputList, ScribeError> {
        runtime()
            .block_on(self.inner.list_outputs(&document_id))
            .map(Into::into)
            .map_err(Into::into)
    }

    /// Where a player can stream this output from, or `None` when this server
    /// sends the file itself and it has to be downloaded first.
    pub fn download_url(
        &self,
        document_id: String,
        format: OutputFormat,
    ) -> Result<Option<String>, ScribeError> {
        runtime()
            .block_on(self.inner.download_url(&document_id, format.into()))
            .map_err(Into::into)
    }

    /// Downloads a completed output and the name to save it under, reporting
    /// how much has arrived as it goes.
    /// Returns `ScribeError::ConversionNotComplete` if still in progress.
    ///
    /// Reports are throttled: audio of a long document arrives in thousands of
    /// chunks, and every report crosses into the host language and hops to its
    /// main thread.
    pub fn download_output(
        &self,
        document_id: String,
        format: OutputFormat,
        progress: Option<Arc<dyn DownloadProgress>>,
    ) -> Result<Download, ScribeError> {
        let mut last_report = Instant::now();
        let mut last_downloaded = 0u64;
        runtime()
            .block_on(self.inner.download_output_with_progress(
                &document_id,
                format.into(),
                |downloaded, total| {
                    let Some(progress) = progress.as_ref() else {
                        return;
                    };
                    let first_or_last = downloaded == 0 || Some(downloaded) == total;
                    if first_or_last || last_report.elapsed() >= PROGRESS_INTERVAL {
                        last_report = Instant::now();
                        last_downloaded = downloaded;
                        progress.on_progress(downloaded, total);
                    }
                },
            ))
            .map(|download| {
                // The last chunk is easy to miss when the total is unknown.
                if let Some(progress) = progress.as_ref() {
                    let downloaded = download.data.len() as u64;
                    if downloaded != last_downloaded {
                        progress.on_progress(downloaded, Some(downloaded));
                    }
                }
                download.into()
            })
            .map_err(Into::into)
    }

    pub fn get_settings(&self, document_id: String) -> Result<Settings, ScribeError> {
        runtime()
            .block_on(self.inner.get_settings(&document_id))
            .map(Into::into)
            .map_err(Into::into)
    }

    pub fn update_settings(
        &self,
        document_id: String,
        update: SettingsUpdate,
    ) -> Result<Settings, ScribeError> {
        let core_update: CoreSettingsUpdate = update.into();
        runtime()
            .block_on(self.inner.update_settings(&document_id, &core_update))
            .map(Into::into)
            .map_err(Into::into)
    }

    pub fn rename_document(
        &self,
        document_id: String,
        title: String,
    ) -> Result<DocumentSummary, ScribeError> {
        runtime()
            .block_on(self.inner.rename_document(&document_id, &title))
            .map(Into::into)
            .map_err(Into::into)
    }

    /// The account-deletion page, with the browser already signed in. Open it
    /// in the system browser, not a web view: the session is established in
    /// the browser's own cookie store.
    pub fn delete_account_url(&self) -> Result<String, ScribeError> {
        runtime()
            .block_on(self.inner.delete_account_url())
            .map_err(Into::into)
    }

    pub fn default_settings(&self) -> Result<Settings, ScribeError> {
        runtime()
            .block_on(self.inner.default_settings())
            .map(Into::into)
            .map_err(Into::into)
    }

    pub fn update_default_settings(&self, update: SettingsUpdate) -> Result<Settings, ScribeError> {
        let core_update: CoreSettingsUpdate = update.into();
        runtime()
            .block_on(self.inner.update_default_settings(&core_update))
            .map(Into::into)
            .map_err(Into::into)
    }

    pub fn register_device(&self, token: String, platform: String) -> Result<(), ScribeError> {
        runtime()
            .block_on(self.inner.register_device(&token, &platform))
            .map_err(Into::into)
    }

    pub fn unregister_device(&self, token: String) -> Result<(), ScribeError> {
        runtime()
            .block_on(self.inner.unregister_device(&token))
            .map_err(Into::into)
    }

    pub fn get_notification_settings(&self) -> Result<NotificationSettings, ScribeError> {
        runtime()
            .block_on(self.inner.get_notification_settings())
            .map(Into::into)
            .map_err(Into::into)
    }

    pub fn update_notification_settings(
        &self,
        push_notify_when_complete: bool,
    ) -> Result<NotificationSettings, ScribeError> {
        runtime()
            .block_on(
                self.inner
                    .update_notification_settings(push_notify_when_complete),
            )
            .map(Into::into)
            .map_err(Into::into)
    }

    pub fn get_account_info(&self) -> Result<AccountInfo, ScribeError> {
        runtime()
            .block_on(self.inner.get_account_info())
            .map(Into::into)
            .map_err(Into::into)
    }

    pub fn billing(&self) -> Result<BillingStatus, ScribeError> {
        runtime()
            .block_on(self.inner.billing())
            .map(Into::into)
            .map_err(Into::into)
    }

    /// Lists the App Store products on sale, in the order to show them.
    pub fn app_store_products(&self) -> Result<Vec<AppStoreProduct>, ScribeError> {
        runtime()
            .block_on(self.inner.app_store_products())
            .map(|products| products.into_iter().map(Into::into).collect())
            .map_err(Into::into)
    }

    /// Credits a completed App Store purchase to the account; see
    /// `ScribeClient::submit_app_store_transaction`.
    pub fn submit_app_store_transaction(
        &self,
        signed_transaction: String,
    ) -> Result<BillingStatus, ScribeError> {
        runtime()
            .block_on(self.inner.submit_app_store_transaction(&signed_transaction))
            .map(Into::into)
            .map_err(Into::into)
    }

    /// Lists the Google Play products on sale, in the order to show them.
    pub fn google_play_products(&self) -> Result<Vec<AppStoreProduct>, ScribeError> {
        runtime()
            .block_on(self.inner.google_play_products())
            .map(|products| products.into_iter().map(Into::into).collect())
            .map_err(Into::into)
    }

    /// Credits a completed Google Play purchase to the account; see
    /// `ScribeClient::submit_google_play_purchase`.
    pub fn submit_google_play_purchase(
        &self,
        product_id: String,
        purchase_token: String,
    ) -> Result<BillingStatus, ScribeError> {
        runtime()
            .block_on(
                self.inner
                    .submit_google_play_purchase(&product_id, &purchase_token),
            )
            .map(Into::into)
            .map_err(Into::into)
    }

    /// Lists every language available for TTS narration.
    pub fn languages(&self) -> Result<Vec<Language>, ScribeError> {
        runtime()
            .block_on(self.inner.languages())
            .map(|langs| {
                langs
                    .into_iter()
                    .map(|l| Language {
                        display_name: l.0,
                        code: l.1,
                    })
                    .collect()
            })
            .map_err(Into::into)
    }

    /// Lists every dialect available for TTS narration, keyed by language code.
    pub fn dialects(&self) -> Result<HashMap<String, Vec<Dialect>>, ScribeError> {
        runtime()
            .block_on(self.inner.dialects())
            .map(|map| {
                map.into_iter()
                    .map(|(k, v)| {
                        let dialects = v
                            .into_iter()
                            .map(|d| Dialect {
                                display_name: d.0,
                                locale: d.1,
                            })
                            .collect();
                        (k, dialects)
                    })
                    .collect()
            })
            .map_err(Into::into)
    }

    /// Lists every Braille translation table available for `brf` output.
    pub fn braille_tables(&self) -> Result<Vec<BrailleTable>, ScribeError> {
        runtime()
            .block_on(self.inner.braille_tables())
            .map(|tables| {
                tables
                    .into_iter()
                    .map(|t| BrailleTable {
                        display_name: t.0,
                        id: t.1,
                    })
                    .collect()
            })
            .map_err(Into::into)
    }

    /// Lists every TTS voice available, keyed by dialect locale.
    pub fn voices(&self) -> Result<HashMap<String, Vec<Voice>>, ScribeError> {
        runtime()
            .block_on(self.inner.voices())
            .map(|map| {
                map.into_iter()
                    .map(|(k, v)| {
                        let voices = v
                            .into_iter()
                            .map(|voice| Voice {
                                display_name: voice.0,
                                short_name: voice.1,
                                has_sample: voice.2,
                            })
                            .collect();
                        (k, voices)
                    })
                    .collect()
            })
            .map_err(Into::into)
    }

    /// Where a voice's sample MP3 can be played from, without a token, so a
    /// media player can stream it. Only voices with `has_sample` have one.
    pub fn voice_sample_url(&self, short_name: String) -> Result<String, ScribeError> {
        self.inner.voice_sample_url(&short_name).map_err(Into::into)
    }

    /// A voice's sample, as MP3 bytes. `ScribeError::NotFound` if it has none.
    pub fn voice_sample(&self, short_name: String) -> Result<Vec<u8>, ScribeError> {
        runtime()
            .block_on(self.inner.voice_sample(&short_name))
            .map_err(Into::into)
    }

    /// The document as a page to read in a web view, without the website's
    /// iframe resizer. Its `<base href>` is `reading_view_files_path()`, a
    /// path with no host, and its images are relative to it. A web view
    /// can't send the token they need, so load the page under a URL scheme of
    /// the app's own and answer each request for a file with `document_file`.
    ///
    /// `ScribeError::ConversionNotComplete` while it is still converting to
    /// HTML, and `ScribeError::NotFound` if it never was.
    pub fn reading_view(&self, document_id: String) -> Result<String, ScribeError> {
        runtime()
            .block_on(self.inner.reading_view(&document_id))
            .map_err(Into::into)
    }

    /// One of a document's stored files, by its path relative to
    /// `reading_view_files_path()`, percent-encoded as it is in the page.
    /// `ScribeError::NotFound` for a file that isn't stored, or a path that
    /// would leave the document's folder.
    pub fn document_file(
        &self,
        document_id: String,
        path: String,
    ) -> Result<crate::DocumentFile, ScribeError> {
        runtime()
            .block_on(self.inner.document_file(&document_id, &path))
            .map(Into::into)
            .map_err(Into::into)
    }
}

/// The path a document's reading view gives as its `<base href>`, with a
/// trailing slash: `/api/documents/<id>/files/`.
#[uniffi::export]
pub fn reading_view_files_path(document_id: String) -> String {
    scribe_client_core::reading_view_files_path(&document_id)
}
