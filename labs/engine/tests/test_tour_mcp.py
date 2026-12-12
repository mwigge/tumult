"""The Tour lab calls the tools of tumult-mcp as an AI agent does: over
Streamable HTTP, one short session per call, with the operator token of the
stack in the header and in the call."""

import pytest
from conftest import DISCOVER, MCP_TOKEN, tool_result

from tour.mcp import McpError, TumultMcp


def test_the_tour_reads_tumult_mcp_and_its_token_from_the_stack():
    assert TumultMcp.from_env({}) is None
    # The setting of a CLI in a shell of a developer is not the lab's.
    assert TumultMcp.from_env({"MCP_URL": "http://tumult-mcp:3100"}) is None
    assert TumultMcp.from_env(
        {"LAB_MCP_URL": "http://tumult-mcp:3100/", "LAB_MCP_TOKEN": " t0ken \n"}
    ) == TumultMcp("http://tumult-mcp:3100", "t0ken")


@pytest.mark.parametrize(
    "settings,reason",
    [
        ({"LAB_MCP_URL": "http://tumult-mcp:3100"}, "LAB_MCP_TOKEN"),
        ({"LAB_MCP_URL": "tumult-mcp:3100", "LAB_MCP_TOKEN": "t"}, "an http address"),
    ],
)
def test_a_tumult_mcp_setting_the_tour_cannot_use_stops_the_lab(settings, reason):
    with pytest.raises(ValueError, match=reason):
        TumultMcp.from_env(settings)


async def test_a_call_opens_a_session_and_sends_the_token_with_the_call(mcp):
    result = await TumultMcp(mcp.url, MCP_TOKEN).call("tumult_discover", {"a": 1})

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
        # tumult-mcp reads the token of a tool call here.
        "_meta": {"authorization": f"Bearer {MCP_TOKEN}"},
    }


@pytest.mark.parametrize("stream", [True, False])
async def test_an_answer_as_json_or_as_an_event_stream_is_read(mcp, stream):
    mcp.stream = stream
    result = await TumultMcp(mcp.url, MCP_TOKEN).call("tumult_discover", {})
    assert result == DISCOVER


async def test_tumult_mcp_that_does_not_answer_is_named(mcp):
    url = mcp.url
    mcp.close()
    with pytest.raises(McpError) as refused:
        await TumultMcp(url, MCP_TOKEN).call("tumult_discover", {})
    assert str(refused.value).startswith(f"tumult-mcp did not answer at {url} (")
    assert str(refused.value).endswith("Start the demo stack with make demo.")


@pytest.mark.parametrize(
    "status,reason",
    [
        (
            401,
            "tumult-mcp refused the token of the labs (HTTP 401). Run make demo "
            "again: it gives the labs and tumult-mcp the same token.",
        ),
        (
            403,
            "tumult-mcp refused the token of the labs (HTTP 403). Run make demo "
            "again: it gives the labs and tumult-mcp the same token.",
        ),
        (500, "tumult-mcp answered HTTP 500."),
    ],
)
async def test_an_http_error_of_tumult_mcp_says_what_it_answered(mcp, status, reason):
    mcp.status = status
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, MCP_TOKEN).call("tumult_discover", {})
    assert str(refused.value) == reason


async def test_a_call_tumult_mcp_refuses_gives_its_reason(mcp):
    mcp.rpc_error = "Unknown tool: tumult_nothing"
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, MCP_TOKEN).call("tumult_nothing", {})
    assert str(refused.value) == (
        "tumult-mcp refused the call: Unknown tool: tumult_nothing"
    )


async def test_a_tool_that_fails_gives_its_own_words(mcp):
    mcp.results["tumult_validate"] = tool_result("parse error: line 3", error=True)
    with pytest.raises(McpError) as failed:
        await TumultMcp(mcp.url, MCP_TOKEN).call("tumult_validate", {})
    assert str(failed.value) == "tumult_validate did not run: parse error: line 3"


async def test_a_server_that_opens_no_session_is_named(mcp):
    mcp.session = False
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, MCP_TOKEN).call("tumult_discover", {})
    assert str(refused.value) == "tumult-mcp opened no session for the call."
    assert [seen["method"] for seen in mcp.seen] == ["initialize"]


@pytest.mark.parametrize("body", ["not json", "event: message\ndata: [1]\n\n", ""])
async def test_an_answer_that_is_not_json_rpc_is_named(mcp, body):
    mcp.body = body
    with pytest.raises(McpError) as refused:
        await TumultMcp(mcp.url, MCP_TOKEN).call("tumult_discover", {})
    assert str(refused.value) == "tumult-mcp gave an answer that is not JSON-RPC."
