# The labs image of the demo stack: Tumult built from this workspace, its
# plugins, oha and the PostgreSQL 16 client by checked pins, and the labs
# shell (labs/engine/labs_app.py) with the lab kit, the Tour
# (labs/engine/tour), the chaos lab, the performance lab, the DR lab and the
# resilience lab.
#
# docker/docker-compose.labs.yml builds it from the repository root with
# five named contexts: `kit` (labs/kit), `chaos` (chaos-lab), `perf`
# (perf-lab), `dr` (dr-lab) and `resilience` (resilience-lab). The root
# .dockerignore leaves chaos-lab, perf-lab, dr-lab and resilience-lab out of
# the main context, so a change of a lesson builds no Rust again.
#
# The builder stage is the one of docker/Dockerfile.tumult, so BuildKit
# reuses its layers and the stack builds Tumult once. A test keeps the two
# stages the same.

FROM rust:1.92.0-bookworm AS builder

WORKDIR /build
COPY . .
RUN cargo build --release -p tumult-cli -p tumult-mcp -p tumult-net && \
    strip target/release/tumult target/release/tumult-mcp target/release/tumult-net-proxyd

# ── Runtime: the base of the chaos lab (Debian 13) ──────────
FROM python:3.12-slim@sha256:05cda9777409a9c3ffddd94a4c476b79f0769a0b4857f0c7ed9226b6800b0d6f AS runtime

# psql, pg_dump and pg_restore of PostgreSQL 16 come first on the PATH, so a
# lab never runs the wrapper of another major.
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 HOME=/tmp \
    PATH=/usr/lib/postgresql/16/bin:$PATH \
    PYTHONPATH=/app:/app/chaos \
    TUMULT_PLUGIN_PATH=/opt/tumult/plugins \
    LAB_TABLE=/app/labs.json
WORKDIR /app

# oha and the client package by the pins of install_tools.py, each checked
# before it is written; apt takes the dependencies of the package from Debian.
COPY labs/engine/install_tools.py /tmp/install_tools.py
# apt reads Debian over HTTPS, so a network that slows or blocks plain HTTP
# on port 80 does not stop the build. The Python base has the CA
# certificates. A download that fails, or stalls for 30 seconds, is tried
# again, up to 5 times.
RUN python /tmp/install_tools.py /usr/local/bin /tmp/debs && \
    printf '%s\n' 'Acquire::Retries "5";' 'Acquire::http::Timeout "30";' \
        'Acquire::https::Timeout "30";' > /etc/apt/apt.conf.d/80-network && \
    sed -i 's|http://|https://|g' /etc/apt/sources.list.d/debian.sources && \
    apt-get update -qq && \
    apt-get install -y --no-install-recommends /tmp/debs/postgresql-client-16_*.deb && \
    rm -rf /var/lib/apt/lists/* /tmp/debs /tmp/install_tools.py && \
    oha --version && psql --version

COPY --from=chaos agent/requirements.txt /app/requirements.txt
RUN pip install --no-cache-dir -r requirements.txt && mkdir /data && chown 10001:10001 /data

COPY --from=builder /build/target/release/tumult /usr/local/bin/tumult
COPY --from=builder /build/target/release/tumult-net-proxyd /usr/local/bin/tumult-net-proxyd
COPY plugins/ /opt/tumult/plugins/
COPY --from=kit labkit/ /app/labkit/
COPY --from=chaos agent/ /app/chaos/agent/
COPY --from=chaos web/ /app/chaos/web/
COPY --from=perf perflab/ /app/perflab/
COPY --from=dr drlab/ /app/drlab/
COPY --from=resilience reslab/ /app/reslab/
COPY labs/engine/tour/ /app/tour/
COPY labs/engine/labs_app.py /app/labs_app.py
# The lab table: which labs the shell hosts, at which path, and their resets.
COPY labs/labs.json /app/labs.json

USER 10001:10001
EXPOSE 8000
CMD ["python", "-m", "uvicorn", "labs_app:app", "--host", "0.0.0.0", "--port", "8000", "--no-access-log", "--no-proxy-headers"]
