import pytest

from scribe_client import ForbiddenError, NotFoundError, ScribeClient, TokenSet


def valid_tokens():
    return TokenSet("at-valid")


def settings_body(**overrides):
    body = {
        "language": "en",
        "dialects": {},
        "voices": {},
        "tts_gender": None,
        "tts_rate": 1.0,
        "braille_translation_table": "en-us-g2.ctb",
        "braille_cells_per_line": 40,
        "braille_split_into_pages": True,
        "braille_lines_per_page": 25,
        "large_print": False,
        "add_image_descriptions": True,
        "math": False,
        "notify_when_complete": False,
    }
    body.update(overrides)
    return body


def test_get_settings_returns_current_document_settings(mock_server):
    mock_server.add_json_route(
        "GET", "/api/documents/doc-1/settings", 200, settings_body()
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    settings = client.get_settings("doc-1")
    assert settings.language == "en"
    assert settings.braille_translation_table == "en-us-g2.ctb"
    assert settings.add_image_descriptions is True
    assert settings.large_print is False
    assert settings.dialects == {}
    assert settings.tts_rate == 1.0
    # A server from before the paper size setting doesn't send it.
    assert settings.paper_size is None
    assert settings.braille_math_code is None


def test_get_settings_returns_the_paper_size(mock_server):
    mock_server.add_json_route(
        "GET", "/api/documents/doc-1/settings", 200, settings_body(paper_size="a4")
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    assert client.get_settings("doc-1").paper_size == "a4"


def test_get_settings_returns_the_braille_math_code(mock_server):
    mock_server.add_json_route(
        "GET", "/api/documents/doc-1/settings", 200, settings_body(braille_math_code="")
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    # An empty string is the default of the braille's language.
    assert client.get_settings("doc-1").braille_math_code == ""


def test_get_settings_raises_not_found_error(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/documents/missing/settings",
        404,
        {"error": {"code": "not_found", "message": "We couldn't find that."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(NotFoundError):
        client.get_settings("missing")


def test_update_settings_sends_only_provided_fields(mock_server):
    mock_server.add_json_route(
        "PATCH",
        "/api/documents/doc-1/settings",
        200,
        settings_body(large_print=True, braille_translation_table="en-gb-g1.utb"),
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    settings = client.update_settings(
        "doc-1", {"large_print": True, "braille_translation_table": "en-gb-g1.utb"}
    )
    assert settings.large_print is True
    assert settings.braille_translation_table == "en-gb-g1.utb"
    [request] = mock_server.recorded_requests
    import json
    body = json.loads(request["body"])
    assert body["settings"] == {
        "large_print": True,
        "braille_translation_table": "en-gb-g1.utb",
    }


def test_update_settings_raises_forbidden_error(mock_server):
    mock_server.add_json_route(
        "PATCH",
        "/api/documents/doc-1/settings",
        403,
        {"error": {"code": "forbidden", "message": "You don't have permission to do that."}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(ForbiddenError):
        client.update_settings("doc-1", {"large_print": True})


def test_languages_returns_name_code_pairs(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/settings/languages",
        200,
        {"languages": [["English", "en"], ["French", "fr"]]},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    languages = client.languages()
    assert languages == [("English", "en"), ("French", "fr")]


def test_dialects_returns_map_of_lists(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/settings/dialects",
        200,
        {"dialects": {"en": [["English (United States)", "en-US"]]}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    dialects = client.dialects()
    assert dialects == {"en": [("English (United States)", "en-US")]}


def test_braille_tables_returns_name_id_pairs(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/settings/braille_tables",
        200,
        {"braille_tables": [["English (U.S.) grade 2", "en-us-g2.ctb"]]},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    tables = client.braille_tables()
    assert tables == [("English (U.S.) grade 2", "en-us-g2.ctb")]


def test_voices_returns_map_of_lists(mock_server):
    mock_server.add_json_route(
        "GET",
        "/api/settings/voices",
        200,
        {"voices": {"en-US": [["Jenny (Female)", "en-US-JennyNeural", True]]}},
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    voices = client.voices()
    assert voices == {"en-US": [("Jenny (Female)", "en-US-JennyNeural", True)]}


def test_voice_sample_downloads_the_mp3_without_a_token(mock_server):
    mock_server.add_bytes_route(
        "GET", "/sounds/tts-samples/en-US-JennyNeural.mp3", 200, b"ID3mp3", "audio/mpeg"
    )
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    assert client.voice_sample("en-US-JennyNeural") == b"ID3mp3"
    headers = {k.lower() for k in mock_server.recorded_requests[0]["headers"]}
    assert "authorization" not in headers


def test_voice_sample_raises_not_found_without_a_sample(mock_server):
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    with pytest.raises(NotFoundError):
        client.voice_sample("xx-XX-NobodyNeural")


def test_voice_sample_url_names_the_file_and_refuses_other_paths(mock_server):
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    assert (
        client.voice_sample_url("en-US-JennyNeural")
        == f"{mock_server.base_url}/sounds/tts-samples/en-US-JennyNeural.mp3"
    )
    for bad in ["", "../secret", "a/b"]:
        with pytest.raises(NotFoundError):
            client.voice_sample_url(bad)


def test_update_settings_sends_a_voices_dict_as_the_json_string_the_server_takes(mock_server):
    import json

    mock_server.add_json_route("PATCH", "/api/documents/doc-1/settings", 200, settings_body())
    client = ScribeClient(mock_server.base_url, "test-client-id", valid_tokens())
    client.update_settings("doc-1", {"voices": {"en-US": "en-US-JennyNeural"}})
    body = json.loads(mock_server.recorded_requests[0]["body"])
    assert json.loads(body["settings"]["voices"]) == {"en-US": "en-US-JennyNeural"}
