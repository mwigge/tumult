"""The Tour lab calls the tools of tumult-mcp as an AI agent does: over
Streamable HTTP, one short session per call, with the token for MCP of the
user demo-tour in the header."""

from pathlib import Path

import pytest
from conftest import DISCOVER, MCP_TOKEN, tool_result

from tour.mcp import McpError, TumultMcp


def test_the_tour_reads_tumult_mcp_and_its_token_file_from_the_stack():
    assert TumultMcp.from_env({}) is None
    # The setting of a CLI in a shell of a developer is not the lab's.
    assert TumultMcp.from_env({"MCP_URL": "http://tumult-mcp:3100"}) is None
    assert TumultMcp.from_env(
        {
            "LAB_MCP_URL": "http://tumult-mcp:3100/",
            "LAB_MCP_TOKEN_FILE": " /lab-daemon/demo-tour.token ",
        }
    ) == TumultMcp("http://tumult-mcp:3100", Path("/lab-daemon/demo-tour.token"))


@pytest.mark.parametrize(
    "settings,reason",
    [
        ({"LAB_MCP_URL": "http://tumult-mcp:3100"}, "LAB_MCP_TOKEN_FILE"),
        (
            {"LAB_MCP_URL": "http://tumult-mcp:3100", "LAB_MCP_TOKEN": "shared"},
            "LAB_MCP_TOKEN_FILE",
        ),
        (
            {"LAB_MCP_URL": "tumult-mcp:3100", "LAB_MCP_TOKEN_FILE": "t"},
            "an http address",
        ),
    ],
)
def test_a_tumult_mcp_setting_the_tour_cannot_use_stops_the_lab(settings, reason):
    with pytest.raises(ValueError, match=reason):
        TumultMcp.from_env(settings)


async def test_a_call_opens_a_session_and_sends_the_token_with_the_call(
    mcp, mcp_token_file
):
    result = await TumultMcp(mcp.url, mcp_token_file).call("tumult_discover", {"a": 1})

    assert result == DISCOVER
    assert [seen["method"] for seen in mcp.seen] == [
        "initialize",
        "notifications/initialized",
        "tools/call",
    ]
    assert {seen["path"] for seen in mcp.seen} == {"/mcp"}
    assert [seen["session"] for seen in mcp.seen] == [None, "session-1", "session-1"]
    assert {seen["authorization"] for seen in mcp.seen} == {f"Bearer {MCP_TOKEN}"}
    assert mcp.seen[0]["accept"] == "application/json, text/event-stream"
    assert mcp.seen[2]["params"] == {
        "name": "tumult_discover",
        "arguments": {"a": 1},
    }


async def test_a_new_token_of_lab_setup_counts_from_the_next_call(mcp, mcp_token_file):
    # make demo renews the token beside labs that keep running.
    client = TumultMcp(mcp.url, mcp_token_file)
    await client.call("tumult_discover", {})
    mcp_token_file.write_text("kro_the_token_of_the_next_start\n")
    mcp.seen.clear()
    await client.call("tumult_discover", {})
    assert {seen["authorization"] for seen in mcp.seen} == {
        "Bearer kro_the_token_of_the_next_start"
    }


async def test_a_token_file_the_tour_cannot_read_is_named_with_the_reason(
    mcp, mcp_token_file
):
    mcp_token_file.unlink()
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, mcp_token_file).call("tumult_discover", {})
    assert str(refused.value) == (
        "The labs cannot read their token for tumult-mcp: [Errno 2] No such file or "
        f"directory: '{mcp_token_file}'. Run make demo again: it gives the tour a new "
        "token."
    )
    assert mcp.seen == []


@pytest.mark.parametrize("text", ["", "a-shared-token-of-tumult-mcp\n"])
async def test_without_a_token_of_a_user_the_tour_asks_tumult_mcp_nothing(
    mcp, mcp_token_file, text
):
    mcp_token_file.write_text(text)
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, mcp_token_file).call("tumult_discover", {})
    assert str(refused.value) == (
        f"The labs have no token for tumult-mcp in {mcp_token_file}. Run make demo "
        "again: it gives the tour a new token."
    )
    assert mcp.seen == []


@pytest.mark.parametrize("stream", [True, False])
async def test_an_answer_as_json_or_as_an_event_stream_is_read(
    mcp, mcp_token_file, stream
):
    mcp.stream = stream
    result = await TumultMcp(mcp.url, mcp_token_file).call("tumult_discover", {})
    assert result == DISCOVER


async def test_tumult_mcp_that_does_not_answer_is_named(mcp, mcp_token_file):
    url = mcp.url
    mcp.close()
    with pytest.raises(McpError) as refused:
        await TumultMcp(url, mcp_token_file).call("tumult_discover", {})
    assert str(refused.value).startswith(f"tumult-mcp did not answer at {url} (")
    assert str(refused.value).endswith("Start the demo stack with make demo.")


@pytest.mark.parametrize(
    "status,reason",
    [
        (
            401,
            "tumult-mcp refused the token of the labs (HTTP 401). Run make demo "
            "again: it gives the tour a new token.",
        ),
        (
            403,
            "tumult-mcp refused the token of the labs (HTTP 403). Run make demo "
            "again: it gives the tour a new token.",
        ),
        (500, "tumult-mcp answered HTTP 500."),
    ],
)
async def test_an_http_error_of_tumult_mcp_says_what_it_answered(
    mcp, mcp_token_file, status, reason
):
    mcp.status = status
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, mcp_token_file).call("tumult_discover", {})
    assert str(refused.value) == reason


async def test_a_call_tumult_mcp_refuses_gives_its_reason(mcp, mcp_token_file):
    mcp.rpc_error = "Unknown tool: tumult_nothing"
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, mcp_token_file).call("tumult_nothing", {})
    assert str(refused.value) == (
        "tumult-mcp refused the call: Unknown tool: tumult_nothing"
    )


async def test_a_tool_that_fails_gives_its_own_words(mcp, mcp_token_file):
    mcp.results["tumult_validate"] = tool_result("parse error: line 3", error=True)
    with pytest.raises(McpError) as failed:
        await TumultMcp(mcp.url, mcp_token_file).call("tumult_validate", {})
    assert str(failed.value) == "tumult_validate did not run: parse error: line 3"


async def test_a_server_that_opens_no_session_is_named(mcp, mcp_token_file):
    mcp.session = False
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, mcp_token_file).call("tumult_discover", {})
    assert str(refused.value) == "tumult-mcp opened no session for the call."
    assert [seen["method"] for seen in mcp.seen] == ["initialize"]


@pytest.mark.parametrize("body", ["not json", "event: message\ndata: [1]\n\n", ""])
async def test_an_answer_that_is_not_json_rpc_is_named(mcp, mcp_token_file, body):
    mcp.body = body
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, mcp_token_file).call("tumult_discover", {})
    assert str(refused.value) == "tumult-mcp gave an answer that is not JSON-RPC."


async def test_each_call_closes_its_session(mcp, mcp_token_file):
    client = TumultMcp(mcp.url, mcp_token_file)
    for _ in range(5):
        await client.call("tumult_run_status", {"run_id": "x"})
    mcp.results["tumult_run_status"] = tool_result("no", error=True)
    with pytest.raises(McpError):
        await client.call("tumult_run_status", {"run_id": "x"})
    assert mcp.sessions == 6
    assert mcp.open == set()


async def test_a_session_that_does_not_close_leaves_the_answer(
    mcp, mcp_token_file, caplog
):
    mcp.closes = 500
    result = await TumultMcp(mcp.url, mcp_token_file).call("tumult_whoami", {})
    assert result["structuredContent"]["role"] == "operator"
    assert "did not close a session of the Tour: HTTP 500" in caplog.text
