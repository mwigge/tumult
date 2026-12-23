"""A small client of tumult-mcp, the MCP server of the demo stack.

The Tour lab calls the tools of tumult-mcp the way an AI agent does: over
Streamable HTTP at `<url>/mcp`, one short session per call (initialize, the
initialized notice, the call, then DELETE), so a restart of the server between
two calls does no harm, and the page that follows a run leaves no session
behind: the server keeps an idle one for a day.

The settings come from the environment of the labs, set by the compose
file of the stack. They are the lab's own:

    LAB_MCP_URL         tumult-mcp, as the labs reach it, such as
                        http://tumult-mcp:3100
    LAB_MCP_TOKEN_FILE  the file with the token for MCP of the user demo-tour,
                        which lab-setup writes; never the bootstrap token of
                        Krönika

The token goes in the Authorization header. Each call reads the file again:
make demo may renew the token while the labs keep running.
"""

import json
import logging
import os
from collections.abc import Mapping
from dataclasses import dataclass
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

import httpx

LOGGER = logging.getLogger(__name__)
PROTOCOL_VERSION = "2025-11-25"
CLIENT = {"name": "tumult-tour-lab", "version": "1.0.0"}
# The daemon answers each call in seconds: no call waits for a run. The
# server gives a call 30 seconds.
CALL_TIMEOUT_S = 45.0
CONNECT_TIMEOUT_S = 5.0
# The form of a token of Krönika. A shared token of tumult-mcp only reads.
TOKEN_PREFIX = "kro_"
RESTART = "Run make demo again: it gives the tour a new token."
NOT_JSON_RPC = "tumult-mcp gave an answer that is not JSON-RPC."


class McpError(RuntimeError):
    """tumult-mcp did not do the call: the message says why, for the learner."""


class ToolRefused(McpError):
    """The tool answered with a refusal: the message has its words."""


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


def facts(tool: str, result: dict) -> dict:
    """The facts in the result of `tool`; McpError when it holds none."""
    structured = result.get("structuredContent")
    found = structured.get("facts") if isinstance(structured, dict) else None
    if not isinstance(found, dict):
        raise McpError(f"{tool} gave no facts.")
    return found


@dataclass(frozen=True)
class TumultMcp:
    """tumult-mcp at `url`, called with the token for MCP in `token_file`."""

    url: str
    token_file: Path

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
        token_file = values.get("LAB_MCP_TOKEN_FILE", "").strip()
        if not token_file:
            raise ValueError(
                "LAB_MCP_URL is set, so LAB_MCP_TOKEN_FILE must name the file "
                "with the token for MCP of demo-tour"
            )
        return cls(url, Path(token_file))

    def _token(self) -> str:
        """The token for MCP; McpError when the file holds none."""
        try:
            token = self.token_file.read_text(encoding="utf-8").strip()
        except (OSError, UnicodeError) as error:
            raise McpError(
                f"The labs cannot read their token for tumult-mcp: {error}. {RESTART}"
            ) from error
        if not token.startswith(TOKEN_PREFIX):
            raise McpError(
                f"The labs have no token for tumult-mcp in {self.token_file}. {RESTART}"
            )
        return token

    async def call(self, tool: str, arguments: Mapping[str, Any]) -> dict:
        """The result of the tool `tool`; McpError with the reason when the
        call did not run."""
        timeout = httpx.Timeout(CALL_TIMEOUT_S, connect=CONNECT_TIMEOUT_S)
        try:
            # The address is tumult-mcp of the stack, set by the compose file.
            async with httpx.AsyncClient(trust_env=False, timeout=timeout) as client:
                client.headers["Authorization"] = f"Bearer {self._token()}"
                session = await self._open(client)
                try:
                    await self._post(
                        client, session, "notifications/initialized", {}, None
                    )
                    result = await self._request(
                        client,
                        session,
                        "tools/call",
                        {"name": tool, "arguments": dict(arguments)},
                    )
                finally:
                    await self._close(client, session)
        except httpx.HTTPError as error:
            raise McpError(
                f"tumult-mcp did not answer at {self.url} "
                f"({type(error).__name__}: {error}). Start the demo stack with "
                "make demo."
            ) from error
        if result.get("isError") is True:
            raise ToolRefused(f"{tool} did not run: {_text(result)}")
        return result

    async def _open(self, client: httpx.AsyncClient) -> str:
        """Initialize a session; its id."""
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
        return session

    async def _close(self, client: httpx.AsyncClient, session: str) -> None:
        """End the session. The call has its answer already, so a failure is
        logged and not raised."""
        try:
            response = await client.delete(
                f"{self.url}/mcp", headers={"mcp-session-id": session}
            )
            failed = None if response.is_success else f"HTTP {response.status_code}"
        except httpx.HTTPError as error:
            failed = type(error).__name__
        if failed:
            LOGGER.warning("tumult-mcp did not close a session of the Tour: %s", failed)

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
        headers = {"Accept": "application/json, text/event-stream"}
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
