#!/usr/bin/env python3
"""Write one OTLP ExportTraceServiceRequest (protobuf) to stdout: spans of
one service, the way the service's own SDK would export them. The daemon's
OTLP/HTTP endpoint takes protobuf, so the message is encoded here by hand
(standard library only) and posted with curl.

    otlp.py --service payments-api --days-ago 3 \
        --resource ict.entity.id=cif-0001 --attr http.route=/pay | \
        curl --data-binary @- -H 'content-type: application/x-protobuf' $URL/v1/traces

`--days-ago` backdates the span; `--num` adds a numeric span attribute;
`--count` repeats the span on that many consecutive earlier days.
`--kind client` sends a client span, the call a service makes to a peer
such as a database: name the peer with `--attr server.address=payments-db`.
`--trace-id`, `--span-id` and `--parent-span-id` (hex) fix the ids of one
span, so a span of one service can be the parent of a span of another:
that is how a call between two services shows.
"""

import argparse
import os
import struct
import sys
import time

DAY_NS = 86_400 * 1_000_000_000
# Span.kind values of OTLP.
KINDS = {"server": 2, "client": 3}


def varint(n):
    out = bytearray()
    while True:
        byte = n & 0x7F
        n >>= 7
        if n:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def field_bytes(number, payload):
    return varint((number << 3) | 2) + varint(len(payload)) + payload


def field_varint(number, value):
    return varint(number << 3) + varint(value)


def field_fixed64(number, value):
    return varint((number << 3) | 1) + struct.pack("<Q", value)


def string_value(key, value):
    any_value = field_bytes(1, value.encode())  # AnyValue.string_value
    return field_bytes(1, key.encode()) + field_bytes(2, any_value)


def double_value(key, value):
    any_value = varint((4 << 3) | 1) + struct.pack("<d", value)  # AnyValue.double_value
    return field_bytes(1, key.encode()) + field_bytes(2, any_value)


def pairs(items):
    out = []
    for item in items:
        key, sep, value = item.partition("=")
        if not sep:
            sys.exit(f"otlp.py: expected key=value, got {item!r}")
        out.append((key, value))
    return out


def span(name, kind, start_ns, attributes, ids):
    trace_id, span_id, parent_id = ids
    parent = field_bytes(4, parent_id) if parent_id else b""  # parent_span_id
    return (
        field_bytes(1, trace_id or os.urandom(16))  # trace_id
        + field_bytes(2, span_id or os.urandom(8))  # span_id
        + parent
        + field_bytes(5, name.encode())  # name
        + field_varint(6, KINDS[kind])  # kind
        + field_fixed64(7, start_ns)  # start_time_unix_nano
        + field_fixed64(8, start_ns + 2_000_000)  # end_time_unix_nano
        + b"".join(field_bytes(9, kv) for kv in attributes)  # attributes
    )


def span_ids(args):
    """The fixed ids of the span as bytes, `None` where one is to be drawn."""

    def hex_id(flag, value, size):
        if value is None:
            return None
        try:
            raw = bytes.fromhex(value)
        except ValueError:
            raw = b""
        if len(raw) != size:
            sys.exit(f"otlp.py: {flag} must be {2 * size} hex digits, got {value!r}")
        return raw

    ids = (
        hex_id("--trace-id", args.trace_id, 16),
        hex_id("--span-id", args.span_id, 8),
        hex_id("--parent-span-id", args.parent_span_id, 8),
    )
    if args.count > 1 and ids[1] is not None:
        sys.exit("otlp.py: --span-id names one span; it cannot go with --count")
    return ids


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--service", required=True)
    parser.add_argument("--name", default="GET /")
    parser.add_argument("--kind", choices=sorted(KINDS), default="server")
    parser.add_argument("--days-ago", type=float, default=0.0)
    parser.add_argument("--count", type=int, default=1)
    parser.add_argument("--resource", action="append", default=[])
    parser.add_argument("--attr", action="append", default=[])
    parser.add_argument("--num", action="append", default=[])
    parser.add_argument("--trace-id")
    parser.add_argument("--span-id")
    parser.add_argument("--parent-span-id")
    args = parser.parse_args()
    ids = span_ids(args)

    resource = b"".join(
        field_bytes(1, string_value(k, v))  # Resource.attributes
        for k, v in [("service.name", args.service)] + pairs(args.resource)
    )
    attributes = [string_value(k, v) for k, v in pairs(args.attr)]
    attributes += [double_value(k, float(v)) for k, v in pairs(args.num)]
    first_ns = time.time_ns() - int(args.days_ago * DAY_NS)
    spans = b"".join(
        field_bytes(
            2, span(args.name, args.kind, first_ns - day * DAY_NS, attributes, ids)
        )  # ScopeSpans.spans
        for day in range(args.count)
    )
    resource_spans = field_bytes(1, resource) + field_bytes(2, spans)
    sys.stdout.buffer.write(field_bytes(1, resource_spans))


main()
