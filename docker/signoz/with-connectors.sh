#!/bin/sh
# with-connectors.sh COMMAND...
#
# Starts tumultd of the demo with a connectors file, so that Krönika reads
# the SigNoz of the stack and tells it of each finished run. The file is
# written at each start, as its links follow the ports of .env. With
# SIGNOZ=0 it names no tool.
#
# The key is not in it. `make demo` makes one when SigNoz is up
# (docker/signoz/read-key.sh) and puts it into the key file. Until then the
# connector says that it has no key, and looks again each minute.
#
# With the profile incident-stand-ins there are two connectors more, for our
# own stand-ins for PagerDuty and incident.io (docker/incident-stand-ins/server.py).
# Their keys are known to everyone and open nothing else, so they stand here.

set -eu

file=/data/connectors.toml
umask 077
if [ "${SIGNOZ:-1}" = 0 ]; then
    echo "# SIGNOZ=0: this demo has no SigNoz to read." > "$file.new"
else
    cat > "$file.new" <<TOML
[[connector]]
name = "signoz-demo"
kind = "signoz"
url = "http://signoz:8080"
browser_url = "http://localhost:${SIGNOZ_PORT:-3301}"
private_address = true
environment = "demo"
key_file = "/data/keys/signoz"
read = ["services", "calls", "alerts", "metrics"]
every_minutes = 1
write_back = true
otlp_url = "http://signoz-ingester:4318"
kronika_url = "http://localhost:${KRONIKA_HOST_HTTP_PORT:-14318}"
TOML
fi
case ",${COMPOSE_PROFILES:-}," in
    *,incident-stand-ins,*)
        mkdir -p /data/keys
        # LOCAL TESTING ONLY: the keys of the stand-ins, not secrets.
        echo "pagerduty-stand-in-read-only" > /data/keys/pagerduty-stand-in
        echo "incident-io-stand-in-viewer" > /data/keys/incident-io-stand-in
        cat >> "$file.new" <<TOML

# Not PagerDuty and not incident.io: a small server of the demo with incidents
# that we made up.
[[connector]]
name = "pagerduty-stand-in"
kind = "pagerduty"
url = "http://incident-stand-ins:8080"
private_address = true
environment = "demo"
key_file = "/data/keys/pagerduty-stand-in"
read = ["incidents"]
every_minutes = 1

[[connector]]
name = "incident-io-stand-in"
kind = "incident_io"
url = "http://incident-stand-ins:8080"
private_address = true
environment = "demo"
key_file = "/data/keys/incident-io-stand-in"
read = ["incidents"]
every_minutes = 1
TOML
        ;;
esac
mv "$file.new" "$file"
export TUMULT_CONNECTORS_FILE="$file"
exec "$@"
