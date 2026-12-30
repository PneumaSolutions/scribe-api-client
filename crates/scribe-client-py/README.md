# scribe-client (Python)

Python bindings for the Scribe document conversion API. This package is a thin, synchronous wrapper (via [PyO3](https://pyo3.rs)) around the Rust [`scribe-client`](https://crates.io/crates/scribe-client) crate, so it behaves the same as the Rust client.

- **Synchronous by design.** Every method blocks until the request completes; there's no `asyncio` API. Under the hood each call runs on a shared Tokio runtime with the GIL released, so other Python threads keep running while a request is in flight.
- **Auto-refreshing tokens.** `ScribeClient` holds a `TokenSet` and refreshes it automatically when it's missing or about to expire, and again if a request unexpectedly comes back `401`.

## Installing

```bash
pip install scribe-client
```

Wheels are built for Linux, macOS and Windows, for Python 3.9 and later.

To build it from source instead, with [maturin](https://www.maturin.rs/):

```bash
cd crates/scribe-client-py
uv venv                      # or: python -m venv .venv
source .venv/bin/activate
uv pip install maturin
maturin develop              # builds the extension and installs it into the venv
```

## Authenticating

The server uses OAuth 2.0 Authorization Code + PKCE. There's no password or client-credentials grant, so a human has to approve access once via a browser; after that, `ScribeClient` handles refreshing the token for you.

```python
from scribe_client import AuthClient, PkceChallenge, ScribeClient

auth = AuthClient(base_url, client_id)
pkce = PkceChallenge()

# Send the user to this URL. After they log in and approve, they're
# redirected to redirect_uri with `code` and `state` query parameters.
url = auth.authorization_url(redirect_uri, pkce)

# Refuse a redirect that didn't come from this sign-in.
if state != pkce.state:
    raise RuntimeError("sign-in redirect has the wrong state")

# Exchange the code (and the verifier from the *same* PkceChallenge) for a
# token set.
tokens = auth.exchange_code(redirect_uri, code, pkce.verifier)

client = ScribeClient(base_url, client_id, tokens)
```

`tokens.access_token`, `tokens.refresh_token`, and `tokens.expires_at` (Unix seconds, or `None`) are readable if you want to persist them between runs — reconstruct a `TokenSet` later with `TokenSet(access_token, refresh_token, expires_at)`.

`AuthClient` doesn't open a browser or listen for the redirect; getting the `code` back is up to your application. The server never shows the code on a page — it only ever redirects to `redirect_uri` — so something has to be listening there. For a desktop app or script, register a loopback URI with a fixed port, such as `http://127.0.0.1:8765/callback`, and run a small HTTP server on that address while the user signs in. See the [top-level README](../../README.md#choosing-a-redirect-uri) for other kinds of app.

See `examples/pkce_flow.py` for a runnable end-to-end version of this, including creating a document and converting it. Given a loopback `SCRIBE_REDIRECT_URI`, it opens the browser and catches the redirect itself:

```bash
export SCRIBE_BASE_URL=https://scribeit.io
export SCRIBE_CLIENT_ID=your-client-id
export SCRIBE_REDIRECT_URI=http://127.0.0.1:8765/callback  # as registered for your app
export SCRIBE_DOCUMENT_PATH=report.docx
uv run --project crates/scribe-client-py crates/scribe-client-py/examples/pkce_flow.py
```

With any other redirect URI, the browser ends up on a page that fails to load after you approve access. That's expected: copy the `code` parameter from the address bar and paste it into the script. A code works only once and expires after a few minutes.

## Documents

```python
# From a file on disk, read as it's uploaded...
document_id = client.create_document_from_path("report.docx")
# ...from bytes you already have in memory...
document_id = client.create_document_from_file("report.docx", data)
# ...or have the server fetch it from a URL.
document_id = client.create_document_from_url("https://example.com/report.pdf")
# Each takes an optional password, for a file you already know is protected.
document_id = client.create_document_from_path("locked.pdf", "hunter2")
```

Creating a document automatically starts an `html_stream` conversion (a fast preview), so the caller has something to show immediately even if the account is out of page credits for a full conversion.

```python
result = client.list_documents()
print(result.pages_remaining)  # None if the account isn't page-metered
for doc in result.documents:
    # doc.title and doc.page_count are None until the server has
    # determined them (e.g. briefly, for a URL-sourced document).
    print(doc.id, doc.title, doc.page_count, doc.inserted_at)
    for output in doc.outputs:
        print(" ", output.format, output.stage, output.progress)

client.delete_document(document_id)
```

`list_outputs(document_id)` returns an `OutputList` for one document — `.outputs`, the same rows `list_documents()` embeds per-document without the document metadata, plus `.is_password_needed`; `get_settings`/`update_settings` read and partially update a document's conversion settings (language, TTS voice, Braille table, and so on — see `Settings`'s attributes for the full set).

```python
settings = client.get_settings(document_id)
client.update_settings(document_id, {"large_print": True})
```

`update_settings` takes a plain dict; only the keys you pass are changed server-side.

`paper_size` is the paper large print is laid out on, `"letter"` or `"a4"`. Until someone chooses one, the server reports its guess from the account's country, and an empty string goes back to that guess. It's `None` from a server older than the setting.

`braille_math_code` is the code math is brailled in, `"nemeth"` or `"ueb"`, or an empty string for the default of the braille's language, which is also what to send to go back to it. It's `None` from a server older than the setting.

## Voices and their samples

`voices()` lists the text-to-speech voices by dialect, each as a `(name, short_name, has_sample)` triple. A voice whose `has_sample` is true has a short MP3 the user can listen to before choosing it, as the Scribe app lets them. `voice_sample_url(short_name)` gives its URL, which needs no token, so you can hand it straight to a media player to stream. `voice_sample(short_name)` downloads the MP3 bytes instead. Both raise `NotFoundError` when there's no sample.

```python
voices = client.voices()
name, short_name, has_sample = voices["en-US"][0]
if has_sample:
    play(client.voice_sample_url(short_name))  # or: data = client.voice_sample(short_name)
client.update_settings(document_id, {"voices": {"en-US": short_name}})
```

## Converting to another format

Creating a document starts only the `html_stream` conversion. Converting to any other format — `pdf`, `epub`, `daisy`, `docx`, `brf`, `ebraille`, `mp3`, `offline_html`, `mobi` — happens over a **real-time channel**, not a REST call, so the server can guarantee it's subscribed to progress on whatever it just started converting.

The server runs one conversion of a document at a time, and `start_conversion` raises `ConversionInProgressError` while another is running. That includes the `html_stream` conversion that creating the document started, unless it turned out to be a preview, so a call straight after creating a document will normally raise it. Wait for that conversion's `"conversion_complete"` event, then call `start_conversion` again:

```python
channel = client.open_document_channel(document_id)
try:
    while True:
        try:
            output_id = channel.start_conversion("pdf")
            break
        except ConversionInProgressError:
            while True:
                event = channel.next_event()
                if event["type"] == "conversion_complete":
                    break
                if event["type"] == "error":
                    raise RuntimeError(event["reason"])

    while True:
        event = channel.next_event()

        if event["type"] == "status":
            print(f"{event['format']}: {event['stage']} {event['progress']:.0%}")
        elif event["type"] == "conversion_complete" and event["format"] == "pdf":
            data = client.download_output(document_id, "pdf")
            break
        elif event["type"] == "error":
            raise RuntimeError(event["reason"])
finally:
    channel.close()
```

Calling `start_conversion` for a format that's already complete just returns that output's existing id without converting it again. Calling it for a format that's still converting raises `ConversionInProgressError`, like any other running conversion.

`next_event()` blocks until the next event arrives and returns it as a dict tagged by `event["type"]`. It sends heartbeats while it waits, which is what keeps the connection open during a long conversion, so keep calling it rather than doing other long work between calls. The server closes a connection it hasn't heard from for about a minute. The connection can still be lost, for example to a network failure, which raises `ScribeApiError`. The conversion carries on without it: open a new channel on the same document, and don't upload it again.


| `type`                | other keys                       | meaning                                    |
| ---------------------- | --------------------------------- | ------------------------------------------- |
| `"status"`              | `format`, `stage`, `progress`, `estimated_time_remaining` | a conversion's stage or progress changed; `estimated_time_remaining` is in milliseconds, or `None` without an estimate |
| `"chunk"`               | `index`, `content`                 | a chunk of streamed HTML (`html_stream` only), live and again on each join; `index` counts from 0 |
| `"conversion_complete"` | `format`, `output_id`              | a format finished converting                 |
| `"error"`               | `reason`                           | an out-of-band error unrelated to a specific call |
| `"password_required"`   | —                                  | the document is protected and hasn't been unlocked |

`stage` is one of `"queue"`, `"start"`, `"convert"`, `"add_image_descriptions"`, or `"complete"`.

Joining the channel also delivers events for any formats that were already converting (or complete) when you joined — including incomplete *parent* formats. (Most formats are rendered from the `html` output, and `daisy` is additionally assembled from `mp3`; the server subscribes you to those automatically when they're not finished yet.) Filter on `event["format"]` if you only care about one format at a time, as in the example above.

## Sending feedback on a document

When a conversion comes out wrong, `submit_document_feedback(document_id, comment)` sends the document to the Scribe team for review, with a comment describing the problem. Please offer this in your app: it's how the team finds out what to improve.

```python
client.submit_document_feedback(document_id, "The table on page 2 lost its headers.")
```

People on the Scribe team will look at the document itself, not just the comment, so let the user know that before you send it. The comment can't be blank; the server rejects one that is, which raises `ScribeApiError`.

## Password-protected documents

A protected PDF can't be converted until its password is supplied. The server reports this in three places: `password_required` is pushed as soon as you join the channel, `start_conversion` raises `PasswordRequiredError` rather than queueing work that can only fail, and `is_password_needed` is set on the document in `list_documents()` and `list_outputs()`.

Pass the password to `start_conversion` to unlock and convert in one call. It's stored against the document, so converting it to further formats later doesn't need it again.

```python
try:
    output_id = channel.start_conversion("pdf")
except PasswordRequiredError:
    output_id = channel.start_conversion("pdf", prompt_for_password())
```

A *wrong* password isn't rejected here — the server accepts it, the converter fails on it, and an `"error"` event with reason `"invalid_password"` arrives from `next_event()`. Prompt again and call `start_conversion` again. A locked document has no outputs at all, so there's nothing to clean up between attempts.

Always `close()` the channel when you're done with it (a `try`/`finally` is the easiest way, as above) — it holds an open WebSocket connection.

## Errors

All exceptions are subclasses of `ScribeApiError`:

| Exception                      | Raised when                                                              |
| ------------------------------- | -------------------------------------------------------------------------- |
| `NotFoundError`                 | the document (or channel) doesn't exist                                    |
| `ForbiddenError`                | the document exists but isn't owned by the current user                   |
| `ConversionNotCompleteError`    | `download_output` was called before that format finished converting       |
| `ConversionInProgressError`     | `start_conversion` was called while a conversion of the document is running |
| `RateLimitedError`              | `start_conversion` was called too many times too quickly                   |
| `PasswordRequiredError`         | the document is a protected file and no password has been supplied         |
| `NeedsPurchaseError`            | the account doesn't have enough page credits for the requested conversion   |
| `InvalidGrantError`             | an OAuth code, refresh token, or PKCE verifier didn't check out            |
| `ScribeApiError` (base)         | anything else the server rejected, or a connection-level failure          |

```python
from scribe_client import NotFoundError

try:
    client.delete_document(document_id)
except NotFoundError:
    print("already gone")
```

## Running the tests

```bash
cd crates/scribe-client-py
maturin develop
pytest
```

Tests don't hit a real server: `tests/conftest.py` runs a small dependency-free HTTP server (stdlib `http.server`) for REST calls, and a hand-rolled WebSocket server (stdlib `socket`, doing the RFC 6455 handshake itself) for exercising `DocumentChannel`.
