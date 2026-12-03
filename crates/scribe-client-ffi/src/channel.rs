use std::sync::Mutex;

use scribe_client_core::{ChannelEvent as CoreChannelEvent, DocumentChannel};

use crate::{runtime, OutputFormat, ScribeError, Stage};

/// An asynchronous event pushed over a [`FfiDocumentChannel`], outside of a
/// direct reply to something the app sent.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum ChannelEvent {
    /// A conversion's stage or progress changed.
    Status {
        format: OutputFormat,
        stage: Stage,
        progress: f64,
        /// Milliseconds until the conversion should be done, or `None`
        /// without an estimate (one that has only just started, or a server
        /// from before it sent this).
        estimated_time_remaining: Option<i64>,
    },
    /// A chunk of streamed HTML content. Only sent for the `html_stream`
    /// format: live while it converts, and on join for the chunks already
    /// streamed, so an app that joins late or reconnects misses none.
    /// A new channel on the same document sends them all again. `index`
    /// counts up from 0, so chunks can be put in order, a gap noticed, and
    /// one already shown dropped. Servers from before
    /// it was added send no `index`, and nothing on join.
    Chunk { index: Option<u64>, content: String },
    /// A format finished converting.
    ConversionComplete {
        format: OutputFormat,
        output_id: String,
    },
    /// The server reported an error unrelated to a specific request the
    /// app made (e.g. a conversion failed after it had already started).
    /// `message` is a sentence to show for it, in the client's locale, from
    /// servers that send one.
    Error {
        reason: String,
        message: Option<String>,
    },
    /// The document is password-protected and hasn't been unlocked yet.
    /// Pushed on join, since a locked document has no outputs and would
    /// otherwise look like a silent channel. Prompt for the password and
    /// pass it to `start_conversion`.
    PasswordRequired,
}

impl From<CoreChannelEvent> for ChannelEvent {
    fn from(e: CoreChannelEvent) -> Self {
        match e {
            CoreChannelEvent::Status {
                format,
                stage,
                progress,
                estimated_time_remaining,
            } => Self::Status {
                format: format.into(),
                stage: stage.into(),
                progress,
                estimated_time_remaining,
            },
            CoreChannelEvent::Chunk { index, content } => Self::Chunk { index, content },
            CoreChannelEvent::ConversionComplete { format, output_id } => {
                Self::ConversionComplete {
                    format: format.into(),
                    output_id,
                }
            }
            CoreChannelEvent::Error { reason, message } => Self::Error { reason, message },
            CoreChannelEvent::PasswordRequired => Self::PasswordRequired,
        }
    }
}

fn channel_closed_err() -> ScribeError {
    ScribeError::ChannelClosed
}

/// A live connection to a document's real-time channel, obtained from
/// [`FfiScribeClient::open_document_channel`]. This is the only way to
/// start converting a format other than the `html_stream` preview that
/// document creation already starts.
///
/// `UniFFI` objects are shared across the FFI boundary (`Arc<Self>`), so the
/// underlying [`DocumentChannel`] (whose methods need exclusive access to
/// its `WebSocket` connection) is guarded by a mutex rather than held by
/// value.
#[derive(uniffi::Object)]
pub struct FfiDocumentChannel {
    inner: Mutex<Option<DocumentChannel>>,
}

impl FfiDocumentChannel {
    /// Wraps a channel the client has just opened. Not exported: a channel is
    /// only ever handed out by `FfiScribeClient::open_document_channel`, which
    /// is what keeps the field private to this module.
    pub(crate) fn new(inner: DocumentChannel) -> Self {
        FfiDocumentChannel {
            inner: Mutex::new(Some(inner)),
        }
    }
}

#[uniffi::export]
impl FfiDocumentChannel {
    /// Starts converting the joined document to `format`, using its
    /// current settings. If that format is already complete, returns its
    /// existing output id. Returns immediately; progress arrives via
    /// subsequent [`Self::next_event`] calls.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::ConversionInProgress`] if any non-preview
    /// conversion of the document is running, including that format and the
    /// `html_stream` that creating the document started (wait for its
    /// `ConversionComplete` event, then call this again),
    /// [`ScribeError::RateLimited`] if too many conversions were started
    /// too quickly, [`ScribeError::NeedsPurchase`] if the account is out
    /// of page credits, [`ScribeError::PasswordRequired`] if the document
    /// is a protected file and `password` was absent or wrong, or
    /// [`ScribeError::ChannelClosed`] if the channel was already closed.
    ///
    /// A wrong `password` isn't detected here: the server accepts it, the
    /// converter rejects it, and a `ChannelEvent::Error` with reason
    /// `invalid_password` arrives from `next_event()`.
    #[uniffi::method(default(password = None))]
    pub fn start_conversion(
        &self,
        format: OutputFormat,
        password: Option<String>,
    ) -> Result<String, ScribeError> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let channel = guard.as_mut().ok_or_else(channel_closed_err)?;
        runtime()
            .block_on(channel.start_conversion(format.into(), password.as_deref()))
            .map_err(Into::into)
    }

    /// Blocks until the next asynchronous event arrives on this channel.
    ///
    /// # Errors
    ///
    /// Returns [`ScribeError::ChannelClosed`] if the channel is already
    /// closed, or closes before another event arrives.
    pub fn next_event(&self) -> Result<ChannelEvent, ScribeError> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let channel = guard.as_mut().ok_or_else(channel_closed_err)?;
        runtime()
            .block_on(channel.next_event())
            .map(Into::into)
            .map_err(Into::into)
    }

    /// Leaves the channel and closes the underlying connection. Safe to
    /// call more than once.
    ///
    /// # Errors
    ///
    /// Returns an error if sending the close frame fails.
    pub fn close(&self) -> Result<(), ScribeError> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(channel) = guard.take() {
            runtime().block_on(channel.close()).map_err(Into::into)
        } else {
            Ok(())
        }
    }
}
