# The lab Postgres 16 server under its control program, pgctl.py. One image
# serves both roles of the pair: LAB_PG_ROLE=primary or LAB_PG_ROLE=standby.
# The lab stops, crashes, starts, copies and pauses a server through the
# control API on port 8008, never through the docker socket.
#
# Hardening, as in the chaos lab, and where Postgres needs an exception:
# - Runs as 10001:10001. The postgres user of the base image moves to that
#   id, because initdb needs a user name for the id it runs as.
# - A read-only root works, but Postgres needs two places it can write: the
#   data directory (a volume at /var/lib/postgresql/data) and the socket
#   directory /var/run/postgresql (a tmpfs). The control program keeps the
#   password file of the standby in that tmpfs.
# - All capabilities can be dropped and no-new-privileges set: nothing
#   changes user or owner at run time.
# - Run it with an init (compose `init: true`): a crash stop kills every
#   server process, and the init reaps them.
# - Limits: shared_buffers is 128 MB by default, so give the container
#   256 MB or more, and 160 pids for 100 connections and the server
#   processes.
# - The base image is pinned by the digest of its multi-platform index, as
#   the other lab bases are, so a rebuild gets the same Postgres. Move the
#   digest on with a release.
FROM postgres:16-alpine@sha256:e7642ac3e515e24afb33f63eb6a21f3326e4c0ae6110129f5ef206ee48502c93

# python3 runs the control program.
RUN apk upgrade --no-cache \
    && apk add --no-cache python3 \
    && sed -i -e 's/^postgres:x:70:70:/postgres:x:10001:10001:/' /etc/passwd \
    && sed -i -e 's/^postgres:x:70:/postgres:x:10001:/' /etc/group \
    && test "$(id -u postgres):$(id -g postgres)" = "10001:10001" \
    && chown 10001:10001 /var/lib/postgresql /var/run/postgresql \
    && install -d -m 0755 /etc/postgresql /opt/lab

# BuildKit gives a folder that COPY makes the mode of --chmod, so a 0444 file
# would land in a folder nobody may enter. The folders exist before the COPY.
COPY --chmod=0444 lab-hba.conf /etc/postgresql/lab-hba.conf
COPY --chmod=0555 initdb/ /docker-entrypoint-initdb.d/
COPY --chmod=0444 pgctl.py /opt/lab/pgctl.py

# The data lives one level below the mount point, so the server owns its
# directory whoever owns the volume.
ENV PGDATA=/var/lib/postgresql/data/pgdata \
    POSTGRES_DB=orders \
    PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1
USER 10001:10001
EXPOSE 5432 8008
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=5s --timeout=5s --start-period=60s --retries=3 \
    CMD ["python3", "/opt/lab/pgctl.py", "check"]
ENTRYPOINT ["python3", "/opt/lab/pgctl.py"]
CMD ["serve"]
