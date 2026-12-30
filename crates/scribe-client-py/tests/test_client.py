import json

import pytest

from scribe_client import (
    ConversionNotCompleteError,
    ForbiddenError,
    NotFoundError,
    NotTrashedError,
    ScribeApiError,
    ScribeClient,
    TokenSet,
)


def valid_tokens():
    return TokenSet("at-valid")


def test_create_document_from_file_returns_document_id(mock_server):
    mock_server.add_json_route(
        "POST", "/api/documents", 200, {"document_id": "doc-1"}
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    document_id = client.create_document_from_file("report.docx", b"pretend docx bytes")
    assert document_id == "doc-1"
    [request] = mock_server.recorded_requests
    assert request["headers"]["authorization"] == "Bearer at-valid"
    assert b"report.docx" in request["body"]


def test_create_document_from_path_uploads_the_file_under_its_name(mock_server, tmp_path):
    mock_server.add_json_route(
        "POST", "/api/documents", 200, {"document_id": "doc-1"}
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    path = tmp_path / "report.pdf"
    path.write_bytes(b"%PDF streamed from disk")
    document_id = client.create_document_from_path(path, "hunter2")
    assert document_id == "doc-1"
    [request] = mock_server.recorded_requests
    assert b"report.pdf" in request["body"]
    assert b"streamed from disk" in request["body"]
    assert b"hunter2" in request["body"]


def test_create_document_from_a_missing_path_raises_file_not_found(mock_server, tmp_path):
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(FileNotFoundError):
        client.create_document_from_path(tmp_path / "missing.pdf")
    assert mock_server.recorded_requests == []


def test_create_document_from_url_returns_document_id(mock_server):
    mock_server.add_json_route(
        "POST", "/api/documents", 200, {"document_id": "doc-2"}
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    document_id = client.create_document_from_url("https://example.com/report.pdf")
    assert document_id == "doc-2"


def test_list_documents_parses_documents_with_embedded_outputs(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/documents",
        200,
        {
            "documents": [
                {
                    "id": "doc-1",
                    "title": "Report",
                    "page_count": 3,
                    "inserted_at": "2026-07-08T20:04:24.000000Z",
                    "outputs": [
                        {
                            "format": "html_stream",
                            "stage": "complete",
                            "progress": 1.0,
                            "estimated_time_remaining": None,
                            "is_preview": False,
                        }
                    ],
                }
            ]
        },
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    documents = client.list_documents().documents
    assert len(documents) == 1
    assert documents[0].id == "doc-1"
    assert documents[0].title == "Report"
    assert documents[0].page_count == 3
    assert len(documents[0].outputs) == 1
    assert documents[0].outputs[0].format == "html_stream"


def test_list_documents_handles_a_null_title(mock_server):
    # A URL-sourced document has no title until the converter determines
    # one; the server returns `"title": null` for it.
    mock_server.add_json_route(
        "GET",
        "/api/documents",
        200,
        {
            "documents": [
                {
                    "id": "doc-1",
                    "title": None,
                    "page_count": None,
                    "inserted_at": "2026-07-09T13:19:30.000000Z",
                    "outputs": [],
                }
            ]
        },
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    documents = client.list_documents().documents

    assert documents[0].title is None


def test_trash_document_succeeds_on_204(mock_server):
    mock_server.add_empty_route("POST", "/api/documents/doc-1/trash", 204)
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    client.trash_document("doc-1")
    [request] = mock_server.recorded_requests
    assert request["method"] == "POST"
    assert request["headers"]["authorization"] == "Bearer at-valid"


def test_trash_document_raises_not_found_error(mock_server):
    mock_server.add_json_route(
        "POST",
        "/api/documents/missing/trash",
        404,
        {"error": {"code": "not_found", "message": "We couldn't find that."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(NotFoundError):
        client.trash_document("missing")


def test_delete_document_permanently_succeeds_on_204(mock_server):
    mock_server.add_empty_route("DELETE", "/api/documents/doc-1", 204)
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    client.delete_document_permanently("doc-1")
    [request] = mock_server.recorded_requests
    assert request["method"] == "DELETE"


def test_delete_document_permanently_raises_not_trashed_error(mock_server):
    mock_server.add_json_route(
        "DELETE",
        "/api/documents/doc-1",
        409,
        {"error": {"code": "not_trashed", "message": "That document isn't trashed."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(NotTrashedError):
        client.delete_document_permanently("doc-1")


def test_recover_document_succeeds_on_204(mock_server):
    mock_server.add_empty_route("POST", "/api/documents/doc-1/recover", 204)
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    client.recover_document("doc-1")
    [request] = mock_server.recorded_requests
    assert request["method"] == "POST"


def test_recover_document_raises_not_found_error(mock_server):
    mock_server.add_json_route(
        "POST",
        "/api/documents/missing/recover",
        404,
        {"error": {"code": "not_found", "message": "We couldn't find that."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(NotFoundError):
        client.recover_document("missing")


def test_list_trashed_documents_parses_rows(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/documents/trash",
        200,
        {
            "documents": [
                {
                    "id": "doc-1",
                    "title": "Report",
                    "page_count": 3,
                    "inserted_at": "2026-07-08T20:04:24.000000Z",
                    "trashed_at": "2026-08-03T13:46:26.000000Z",
                    "permanently_delete_at": "2026-08-10T13:46:26.000000Z",
                }
            ]
        },
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    documents = client.list_trashed_documents()
    assert len(documents) == 1
    assert documents[0].id == "doc-1"
    assert documents[0].title == "Report"
    assert documents[0].trashed_at == "2026-08-03T13:46:26.000000Z"
    assert documents[0].permanently_delete_at == "2026-08-10T13:46:26.000000Z"


def test_submit_document_feedback_posts_the_comment(mock_server):
    mock_server.add_json_route("POST", "/api/documents/doc-1/feedback", 200, {"ok": True})
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    assert client.submit_document_feedback("doc-1", "The table on page 2 lost its headers.") is None
    [request] = mock_server.recorded_requests
    assert request["method"] == "POST"
    assert request["headers"]["authorization"] == "Bearer at-valid"
    assert json.loads(request["body"]) == {"comment": "The table on page 2 lost its headers."}


def test_submit_document_feedback_raises_not_found_error(mock_server):
    mock_server.add_json_route(
        "POST",
        "/api/documents/missing/feedback",
        404,
        {"error": {"code": "not_found", "message": "We couldn't find that document."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(NotFoundError):
        client.submit_document_feedback("missing", "The headings are wrong.")


def test_submit_document_feedback_raises_when_the_comment_is_blank(mock_server):
    message = "Please enter a comment before submitting."
    mock_server.add_json_route(
        "POST",
        "/api/documents/doc-1/feedback",
        422,
        {"error": {"code": "validation_failed", "message": message}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(ScribeApiError, match=message):
        client.submit_document_feedback("doc-1", " ")


def test_list_outputs_parses_in_progress_and_complete_rows(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/documents/doc-1/outputs",
        200,
        {
            "outputs": [
                {
                    "format": "html_stream",
                    "stage": "convert",
                    "progress": 0.5,
                    "estimated_time_remaining": 10,
                    "is_preview": True,
                },
                {
                    "format": "pdf",
                    "stage": "complete",
                    "progress": 1.0,
                    "estimated_time_remaining": None,
                    "is_preview": False,
                },
            ]
        },
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    outputs = client.list_outputs("doc-1").outputs
    assert len(outputs) == 2
    assert outputs[0].format == "html_stream"
    assert outputs[0].stage == "convert"
    assert outputs[0].progress == 0.5
    assert outputs[0].estimated_time_remaining == 10
    assert outputs[0].is_preview is True
    assert outputs[1].format == "pdf"
    assert outputs[1].stage == "complete"
    assert outputs[1].estimated_time_remaining is None


def test_list_outputs_raises_not_found_error(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/documents/missing/outputs",
        404,
        {"error": {"code": "not_found", "message": "We couldn't find that."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(NotFoundError):
        client.list_outputs("missing")


def test_list_outputs_raises_forbidden_error(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/documents/other-users-doc/outputs",
        403,
        {"error": {"code": "forbidden", "message": "You don't have permission to do that."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(ForbiddenError):
        client.list_outputs("other-users-doc")


def test_download_output_returns_bytes_when_complete(mock_server):
    mock_server.add_bytes_route(
        "GET", "/api/documents/doc-1/outputs/pdf/download", 200, b"%PDF-1.4 fake"
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    data = client.download_output("doc-1", "pdf")
    assert data == b"%PDF-1.4 fake"


def test_download_output_raises_conversion_not_complete_error(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/documents/doc-1/outputs/pdf/download",
        409,
        {"error": {"code": "conversion_not_complete", "message": "This file isn't ready yet."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(ConversionNotCompleteError):
        client.download_output("doc-1", "pdf")


def test_download_output_rejects_unrecognized_format(mock_server):
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(ValueError):
        client.download_output("doc-1", "not_a_format")


def test_a_401_triggers_refresh_and_retries_once(mock_server):
    call_count = {"outputs": 0}

    def outputs_handler(req, _body):
        call_count["outputs"] += 1
        if req.headers["authorization"] == "Bearer at-stale":
            req.send_response(401)
            req.end_headers()
        else:
            payload = b'{"outputs": []}'
            req.send_response(200)
            req.send_header("Content-Type", "application/json")
            req.send_header("Content-Length", str(len(payload)))
            req.end_headers()
            req.wfile.write(payload)

    mock_server.routes[("GET", "/api/documents/doc-1/outputs")] = outputs_handler
    mock_server.add_json_route(
        "POST",
        "/oauth/token",
        200,
        {"access_token": "at-fresh", "refresh_token": "rt-fresh", "expires_in": 3600},
    )
    stale_tokens = TokenSet("at-stale", "rt-stale")
    client = ScribeClient(mock_server.base_url, "test-client-id", stale_tokens)
    outputs = client.list_outputs("doc-1").outputs
    assert outputs == []
    assert call_count["outputs"] == 2


def test_list_outputs_reports_a_locked_document(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/documents/doc-1/outputs",
        200,
        {"outputs": [], "is_password_needed": True},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    result = client.list_outputs("doc-1")
    assert result.outputs == []
    assert result.is_password_needed is True


def test_create_document_from_file_sends_the_password(mock_server):
    mock_server.add_json_route("POST", "/api/documents", 200, {"document_id": "doc-1"})
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    document_id = client.create_document_from_file("locked.pdf", b"%PDF", "hunter2")
    assert document_id == "doc-1"
    [request] = mock_server.recorded_requests
    assert b"document[password]" in request["body"]
    assert b"hunter2" in request["body"]


def test_create_document_from_file_omits_an_absent_password(mock_server):
    mock_server.add_json_route("POST", "/api/documents", 200, {"document_id": "doc-1"})
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    client.create_document_from_file("plain.pdf", b"%PDF")
    [request] = mock_server.recorded_requests
    assert b"document[password]" not in request["body"]


def test_a_locale_is_sent_as_accept_language(mock_server):
    mock_server.add_json_route(
        "POST", "/api/documents", 200, {"document_id": "doc-3"}
    )
    client = ScribeClient(
        mock_server.base_url, "test-client-id", valid_tokens(), locale="de"
    )
    client.create_document_from_url("https://example.com/report.pdf")
    [request] = mock_server.recorded_requests
    assert request["headers"]["accept-language"] == "de"


def test_without_a_locale_no_accept_language_is_sent(mock_server):
    mock_server.add_json_route(
        "POST", "/api/documents", 200, {"document_id": "doc-4"}
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    client.create_document_from_url("https://example.com/report.pdf")
    [request] = mock_server.recorded_requests
    assert "accept-language" not in request["headers"]
