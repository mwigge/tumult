"""A small client of tumult-mcp, the MCP server of the demo stack.

The Tour lab calls the tools of tumult-mcp the way an AI agent does: over
Streamable HTTP at `<url>/mcp`, one short session per call (initialize, the
initialized notice, then the call), so a restart of the server between two
calls does no harm.

The settings come from the environment of the labs, set by the compose
file of the stack. They are the lab's own:

    LAB_MCP_URL    tumult-mcp, as the labs reach it, such as http://tumult-mcp:3100
    LAB_MCP_TOKEN  the operator token of tumult-mcp (TUMULT_MCP_TOKEN of .env),
                   never the bootstrap token of Krönika

The token goes in the Authorization header and in `_meta.authorization` of a
tool call, where tumult-mcp reads it.
"""

import json
import os
from collections.abc import Mapping
from dataclasses import dataclass
from typing import Any
from urllib.parse import urlsplit

import httpx

PROTOCOL_VERSION = "2025-11-25"
CLIENT = {"name": "tumult-tour-lab", "version": "1.0.0"}
# A run of a demo experiment takes seconds; a slow one gets room to spare.
CALL_TIMEOUT_S = 300.0
CONNECT_TIMEOUT_S = 5.0
RESTART = "Run make demo again: it gives the labs and tumult-mcp the same token."
NOT_JSON_RPC = "tumult-mcp gave an answer that is not JSON-RPC."


class McpError(RuntimeError):
    """tumult-mcp did not do the call: the message says why, for the learner."""


def _message(body: str) -> dict:
    """The JSON-RPC answer in `body`: plain JSON, or the data of an event."""
    text = body.lstrip()
    if text.startswith("{"):
        try:
            found = json.loads(text)
        except ValueError:
            raise McpError(NOT_JSON_RPC) from None
        return _checked(found)
    data: list[str] = []
    for line in [*body.splitlines(), ""]:
        if line.startswith("data:"):
            data.append(line.removeprefix("data:").removeprefix(" "))
            continue
        if line or not data:
            continue
        try:
            return _checked(json.loads("\n".join(data)))
        except (ValueError, McpError):
            data = []
    raise McpError(NOT_JSON_RPC)


def _checked(found: Any) -> dict:
    if not isinstance(found, dict) or not ({"result", "error"} & set(found)):
        raise McpError(NOT_JSON_RPC)
    return found


def _result(answer: dict) -> dict:
    """The result of a JSON-RPC answer; McpError with the reason of an error."""
    if "error" in answer:
        error = answer["error"]
        reason = error.get("message") if isinstance(error, dict) else error
        raise McpError(f"tumult-mcp refused the call: {reason}")
    result = answer["result"]
    if not isinstance(result, dict):
        raise McpError(NOT_JSON_RPC)
    return result


def _text(result: dict) -> str:
    """The text blocks of a tool result, joined."""
    blocks = result.get("content")
    if not isinstance(blocks, list):
        return ""
    return "\n".join(
        block["text"]
        for block in blocks
        if isinstance(block, dict) and isinstance(block.get("text"), str)
    ).strip()


@dataclass(frozen=True)
class TumultMcp:
    """tumult-mcp at `url`, called with the operator token `token`."""

    url: str
    token: str

    @classmethod
    def from_env(cls, environ: Mapping[str, str] | None = None) -> "TumultMcp | None":
        """tumult-mcp of the stack, or None when the labs run without it.

        Raises ValueError for a setting the Tour cannot use, so a lab with a
        wrong setting does not start.
        """
        values = os.environ if environ is None else environ
        url = values.get("LAB_MCP_URL", "").strip().rstrip("/")
        if not url:
            return None
        if urlsplit(url).scheme not in {"http", "https"}:
            raise ValueError(
                f"LAB_MCP_URL must be an http address, such as "
                f"http://tumult-mcp:3100, not {url!r}"
            )
        token = values.get("LAB_MCP_TOKEN", "").strip()
        if not token:
            raise ValueError(
                "LAB_MCP_URL is set, so LAB_MCP_TOKEN must hold the token of tumult-mcp"
            )
        return cls(url, token)

    async def call(self, tool: str, arguments: Mapping[str, Any]) -> dict:
        """The result of the tool `tool`; McpError with the reason when the
        call did not run."""
        timeout = httpx.Timeout(CALL_TIMEOUT_S, connect=CONNECT_TIMEOUT_S)
        try:
            # The address is tumult-mcp of the stack, set by the compose file.
            async with httpx.AsyncClient(trust_env=False, timeout=timeout) as client:
                session = await self._open(client)
                result = await self._request(
                    client,
                    session,
                    "tools/call",
                    {
                        "name": tool,
                        "arguments": dict(arguments),
                        "_meta": {"authorization": f"Bearer {self.token}"},
                    },
                )
        except httpx.HTTPError as error:
            raise McpError(
                f"tumult-mcp did not answer at {self.url} "
                f"({type(error).__name__}: {error}). Start the demo stack with "
                "make demo."
            ) from error
        if result.get("isError") is True:
            raise McpError(f"{tool} did not run: {_text(result)}")
        return result

    async def _open(self, client: httpx.AsyncClient) -> str:
        """Initialize a session and send the initialized notice; its id."""
        params = {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": CLIENT,
        }
        response = await self._post(client, None, "initialize", params, 1)
        _result(_message(response.text))
        session = response.headers.get("mcp-session-id")
        if not session:
            raise McpError("tumult-mcp opened no session for the call.")
        await self._post(client, session, "notifications/initialized", {}, None)
        return session

    async def _request(
        self, client: httpx.AsyncClient, session: str, method: str, params: dict
    ) -> dict:
        response = await self._post(client, session, method, params, 2)
        return _result(_message(response.text))

    async def _post(
        self,
        client: httpx.AsyncClient,
        session: str | None,
        method: str,
        params: dict,
        request_id: int | None,
    ) -> httpx.Response:
        message: dict[str, Any] = {"jsonrpc": "2.0", "method": method, "params": params}
        if request_id is not None:
            message["id"] = request_id
        headers = {
            "Accept": "application/json, text/event-stream",
            "Authorization": f"Bearer {self.token}",
        }
        if session:
            headers["mcp-session-id"] = session
        response = await client.post(f"{self.url}/mcp", json=message, headers=headers)
        if response.status_code in {401, 403}:
            raise McpError(
                f"tumult-mcp refused the token of the labs "
                f"(HTTP {response.status_code}). {RESTART}"
            )
        if not response.is_success:
            raise McpError(f"tumult-mcp answered HTTP {response.status_code}.")
        return response
