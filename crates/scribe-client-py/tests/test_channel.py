import importlib.util
from pathlib import Path

from scribe_client import NotFoundError, PasswordRequiredError, ScribeClient, TokenSet


def valid_tokens():
    return TokenSet("at-valid")


def load_pkce_flow_example():
    path = Path(__file__).parent.parent / "examples" / "pkce_flow.py"
    spec = importlib.util.spec_from_file_location("pkce_flow", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_example_waits_out_the_html_stream_a_new_document_starts(fake_channel_server):
    starts = []

    def script(conn):
        join_ref, ref, topic, _event, _payload = conn.recv_json()
        conn.send_json([join_ref, ref, topic, "phx_reply", {"status": "ok", "response": {}}])

        _join_ref, ref, topic, _event, payload = conn.recv_json()
        starts.append(payload["format"])
        conn.send_json(
            [
                join_ref,
                ref,
                topic,
                "phx_reply",
                {"status": "error", "response": {"reason": "conversion_in_progress"}},
            ]
        )
        conn.send_json(
            [join_ref, None, topic, "status", {"format": "html_stream", "stage": "convert", "progress": 0.5}]
        )
        conn.send_json(
            [join_ref, None, topic, "conversion_complete", {"format": "html_stream", "output_id": "out-0"}]
        )

        _join_ref, ref, topic, _event, payload = conn.recv_json()
        starts.append(payload["format"])
        conn.send_json(
            [join_ref, ref, topic, "phx_reply", {"status": "ok", "response": {"output_id": "out-1"}}]
        )

    server = fake_channel_server(script)
    client = ScribeClient(server.base_url, "test-client-id", valid_tokens())
    channel = client.open_document_channel("doc-1")
    try:
        load_pkce_flow_example().start_when_free(channel, "brf")
    finally:
        channel.close()
    server.join()
    assert starts == ["brf", "brf"]


def test_open_document_channel_start_conversion_and_events(fake_channel_server):
    def script(conn):
        join_ref, ref, topic, event, _payload = conn.recv_json()
        assert event == "phx_join"
        conn.send_json([join_ref, ref, topic, "phx_reply", {"status": "ok", "response": {}}])
        _join_ref, ref, topic, event, payload = conn.recv_json()
        assert event == "start_conversion"
        assert payload["format"] == "pdf"
        conn.send_json(
            [join_ref, ref, topic, "phx_reply", {"status": "ok", "response": {"output_id": "out-1"}}]
        )
        conn.send_json(
            [
                join_ref,
                None,
                topic,
                "status",
                {"format": "pdf", "stage": "convert", "progress": 0.5, "estimated_time_remaining": 42000},
            ]
        )
        conn.send_json(
            [join_ref, None, topic, "conversion_complete", {"format": "pdf", "output_id": "out-1"}]
        )

    server = fake_channel_server(script)
    client = ScribeClient(server.base_url, "test-client-id", valid_tokens())
    channel = client.open_document_channel("doc-1")
    try:
        output_id = channel.start_conversion("pdf")
        assert output_id == "out-1"
        status_event = channel.next_event()
        assert status_event == {
            "type": "status",
            "format": "pdf",
            "stage": "convert",
            "progress": 0.5,
            "estimated_time_remaining": 42000,
        }
        complete_event = channel.next_event()
        assert complete_event == {
            "type": "conversion_complete",
            "format": "pdf",
            "output_id": "out-1",
        }
    finally:
        channel.close()
    server.join()


def test_open_document_channel_join_error_raises_not_found(fake_channel_server):
    def script(conn):
        join_ref, ref, topic, _event, _payload = conn.recv_json()
        conn.send_json(
            [join_ref, ref, topic, "phx_reply", {"status": "error", "response": {"reason": "not_found"}}]
        )

    server = fake_channel_server(script)
    client = ScribeClient(server.base_url, "test-client-id", valid_tokens())
    try:
        client.open_document_channel("missing")
        raise AssertionError("expected NotFoundError")
    except NotFoundError:
        pass
    server.join()


def test_start_conversion_sends_the_password_and_password_required_surfaces(
    fake_channel_server,
):
    def script(conn):
        join_ref, ref, topic, _event, _payload = conn.recv_json()
        conn.send_json([join_ref, ref, topic, "phx_reply", {"status": "ok", "response": {}}])
        conn.send_json([join_ref, None, topic, "password_required", {}])
        _join_ref, ref, topic, event, payload = conn.recv_json()
        assert event == "start_conversion"
        assert payload["password"] == "hunter2"
        conn.send_json(
            [join_ref, ref, topic, "phx_reply", {"status": "ok", "response": {"output_id": "out-1"}}]
        )

    server = fake_channel_server(script)
    client = ScribeClient(server.base_url, "test-client-id", valid_tokens())
    channel = client.open_document_channel("doc-1")
    try:
        assert channel.next_event() == {"type": "password_required"}
        assert channel.start_conversion("pdf", "hunter2") == "out-1"
    finally:
        channel.close()


def test_start_conversion_raises_password_required_for_a_locked_document(
    fake_channel_server,
):
    def script(conn):
        join_ref, ref, topic, _event, _payload = conn.recv_json()
        conn.send_json([join_ref, ref, topic, "phx_reply", {"status": "ok", "response": {}}])
        _join_ref, ref, topic, _event, _payload = conn.recv_json()
        conn.send_json(
            [
                join_ref,
                ref,
                topic,
                "phx_reply",
                {"status": "error", "response": {"reason": "password_required"}},
            ]
        )

    server = fake_channel_server(script)
    client = ScribeClient(server.base_url, "test-client-id", valid_tokens())
    channel = client.open_document_channel("doc-1")
    try:
        import pytest

        with pytest.raises(PasswordRequiredError):
            channel.start_conversion("pdf")
    finally:
        channel.close()
