# The labs image of the demo stack: Tumult of the image tumult, its
# plugins, oha and the PostgreSQL 16 client by checked pins, and the labs
# shell (labs/engine/labs_app.py) with the lab kit, the Tour
# (labs/engine/tour), the chaos lab, the performance lab, the DR lab and the
# resilience lab.
#
# docker/docker-compose.labs.yml builds it from the repository root with
# five named contexts: `kit` (labs/kit), `chaos` (chaos-lab), `perf`
# (perf-lab), `dr` (dr-lab) and `resilience` (resilience-lab). The root
# .dockerignore leaves chaos-lab, perf-lab, dr-lab and resilience-lab out of
# the main context.
#
# tumult and its network helper come from the image tumult, as tumult-mcp
# does: scripts/demo-up.sh builds that image from this workspace first, or
# pulls the one of the release of a clean clone at its tag. So the labs
# image builds no Rust: the stack builds Tumult once, or not at all. Build
# the image tumult before this one by hand
# (docker build -f docker/Dockerfile.tumult -t tumult .).

ARG TUMULT_IMAGE=tumult
FROM ${TUMULT_IMAGE} AS tumult

# ── Runtime: the base of the chaos lab (Debian 13) ──────────
FROM python:3.13-slim@sha256:8ecf205d1da0963036b80808e1d91b2a92c6eb305ecf9e663b5b4934e33d0f1f AS runtime

# psql, pg_dump and pg_restore of PostgreSQL 16 come first on the PATH, so a
# lab never runs the wrapper of another major.
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 HOME=/tmp \
    PATH=/usr/lib/postgresql/16/bin:$PATH \
    PYTHONPATH=/app:/app/chaos \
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
RUN pip install --no-cache-dir -r requirements.txt && python -m pip uninstall -y pip \
    && mkdir /data && chown 10001:10001 /data \
    && install -d -m 0755 /etc/tumult

COPY --from=tumult /usr/local/bin/tumult /usr/local/bin/tumult
COPY --from=tumult /usr/local/bin/tumult-net-proxyd /usr/local/bin/tumult-net-proxyd
# Tumult runs its script plugins from the binary. The folder stays for the
# lessons that read a plugin script by its path: the restore of the DR lab.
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
# The tool policy of the labs (docker/policies/labs.toon) as the system
# policy, owned by root with mode 0644, as Tumult wants. The labs run
# tumult on the CLI, where a plain request needs no entry; the list says
# which hosts the lessons call, so a run on a service takes them too. A
# step that sends the control token of the lab goes only to a listed host,
# on the CLI too. While this file is there the CLI does not read
# ~/.tumult/tools.toon, and the tumult tools allow commands refuse to
# write it. The file allows no process step: the lessons run only the tools
# of Tumult. It passes PGPASSWORD to the steps of the Postgres plugin, and
# puts the PostgreSQL 16 client first on the path where the plugin finds
# psql, pg_dump and pg_restore.
# shop:5000: baseline, fault, regression, saturation, slo, soak, tail of
#   the performance lab; budget-heavy, budget-small, gameday-fallback,
#   gameday-payday, payday-failover, slow-third-party, timeout-and-fallback
#   of the resilience lab
# chaos-target:5000: bounded of the chaos lab; budget-heavy,
#   gameday-fallback, slow-third-party, timeout-and-fallback of the
#   resilience lab (the payment provider)
# dr-orders:8080: backup-restore, failover, missed-target, rto-rpo,
#   switchover of the DR lab; gameday-payday, payday-failover of the
#   resilience lab
# lab-pg-primary:8008: failover, switchover of the DR lab; gameday-payday,
#   payday-failover of the resilience lab
# lab-pg-standby:8008: failover of the DR lab
# A step starts with a small environment: step_env passes PGPASSWORD to
# the Postgres plugin, and step_path puts the PostgreSQL 16 client first,
# as PATH does above. service_functions names the backup, and the drop
# and the restore of the one database orders, of the DR lab: a service
# needs them, the CLI of the engine does not.
COPY --chmod=0644 docker/policies/labs.toon /etc/tumult/tools.toon

USER 10001:10001
EXPOSE 8000
CMD ["python", "-m", "uvicorn", "labs_app:app", "--host", "0.0.0.0", "--port", "8000", "--no-access-log", "--no-proxy-headers"]
