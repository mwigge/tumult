# Tumult — development commands
#
# Usage:
#   make up              Start chaos targets + SigNoz observability
#   make up-targets      Start chaos targets only (PostgreSQL, Redis, Kafka, SSH)
#   make up-observe      Start observability only (SigNoz + OTel Collector)
#   make up-classic      Start chaos targets + Jaeger/Prometheus/Grafana
#   make demo            Start the demo, the web UI and SigNoz as one stack (SIGNOZ=0 leaves SigNoz out)
#   make demo-down       Stop the demo and the web UI and delete their data
#   make ui              Start the web UI with demo data and print its address
#   make ui-down         Stop the demo and the web UI and keep their data
#   make ui-reset        Delete the demo data of the web UI and start again (lost password)
#   make down            Stop the lab and keep its data
#   make wipe            Stop the lab and delete its data (SigNoz account, dashboards, traces)
#   make status          Show container health
#   make test            Run all Rust tests
#   make e2e             Run e2e tests (requires up)
#   make lint            Run fmt + clippy + pedantic warnings
#   make demo-test       Run fmt + clippy + tests of the three demo crates
#   make precommit       Run the checks of CI, then the mutation tests
#   make build           Build release binary

COMPOSE_TARGETS = docker compose -f docker/docker-compose.yml
COMPOSE_OBSERVE = docker compose -f docker/docker-compose.observability.yml
COMPOSE_FULL    = $(COMPOSE_TARGETS) -f docker/docker-compose.observability.yml
COMPOSE_CLASSIC = $(COMPOSE_FULL) --profile classic
# The demo and Krönika, the web UI, are one compose project on one network,
# with the values of .env.
COMPOSE_DEMO    = docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml
# SigNoz is on by default. SIGNOZ=0 leaves it out on a small machine: no
# SigNoz container, and the collector reads signoz-0.yaml.
DEMO_UP         = up -d
ifeq ($(SIGNOZ),0)
DEMO_UP        += --scale signoz=0
endif

.PHONY: up up-targets up-observe up-classic down wipe status reset logs \
        ssh-key test e2e mutants lint demo-test precommit build clean \
        demo demo-down demo-check demo-base demo-env ui-check ui ui-down ui-reset

# ── Docker Infrastructure ──────────────────────────────────────

up:
	$(COMPOSE_FULL) up -d
	@echo "Waiting for services to be healthy..."
	@sleep 10
	$(COMPOSE_FULL) ps
	@echo ""
	@echo "Importing SigNoz dashboards..."
	@bash docker/signoz/dashboards/import-dashboards.sh http://localhost:3301 || echo "  (dashboards not imported: see docker/signoz/README.md, then run 'make dashboards')"
	@echo ""
	@echo "SigNoz UI:      http://localhost:3301"
	@echo "OTLP endpoint:  http://localhost:14317"

up-targets:
	$(COMPOSE_TARGETS) up -d --wait --wait-timeout 120
	$(COMPOSE_TARGETS) ps

up-observe:
	$(COMPOSE_OBSERVE) up -d
	@sleep 5
	$(COMPOSE_OBSERVE) ps
	@echo ""
	@echo "SigNoz UI:      http://localhost:3301"
	@echo "OTLP endpoint:  http://localhost:14317"

up-classic:
	$(COMPOSE_CLASSIC) up -d
	@sleep 5
	$(COMPOSE_CLASSIC) ps
	@echo ""
	@echo "Jaeger:     http://localhost:16686"
	@echo "Grafana:    http://localhost:13000  (admin/tumult)"
	@echo "Prometheus: http://localhost:19090"

dashboards:
	@echo "Importing SigNoz dashboards..."
	@bash docker/signoz/dashboards/import-dashboards.sh http://localhost:3301
	@echo ""
	@echo "Open SigNoz: http://localhost:3301 → Dashboards"

# ── One-command demo ────────────────────────────────
# See demo/CONTRACT.md and demo/README.md. One compose project, tumult-demo,
# on one network `tumult-demo`: the demo system and Krönika.

# The tumult-mcp image builds FROM the full `tumult` image, so build that
# base first. Reused by both `demo` and `demo-check`.
demo-base:
	@echo "Building tumult base image (base for tumult-mcp)..."
	docker build -f docker/Dockerfile.tumult -t tumult .

# The three KRONIKA_* values the stack needs, in .env: the script writes the
# ones that are missing, and starts nothing.
demo-env:
	@sh scripts/ui-up.sh --env-only

demo: demo-base demo-env
	$(COMPOSE_DEMO) build
	$(COMPOSE_DEMO) $(DEMO_UP)
	@echo ""
	@echo "Waiting for health + running the fault sweep once to populate dashboards..."
	@COMPOSE_DEMO="$(COMPOSE_DEMO)" bash scripts/demo-check.sh --mode populate
ifneq ($(SIGNOZ),0)
	@echo ""
	@echo "Importing SigNoz dashboards..."
	@bash docker/signoz/dashboards/import-dashboards.sh http://localhost:3301 || echo "  (dashboards not imported: see docker/signoz/README.md, then run 'make dashboards')"
endif
	@echo ""
	@echo "=================================================================="
	@echo "  The Tumult demo is up on the 'tumult-demo' network"
	@echo "=================================================================="
ifneq ($(SIGNOZ),0)
	@echo "  SigNoz (traces/metrics) ... http://localhost:3301"
endif
	@echo "  Control panel ............. http://localhost:8088"
	@echo "  Demo app (order service) .. http://localhost:8080"
	@echo "  Tumult MCP (HTTP) ......... http://localhost:3100/mcp"
	@echo "------------------------------------------------------------------"
	@echo "  Golden path in the control panel (http://localhost:8088):"
	@echo "    1. Run a fault card      → inject a real fault"
	@echo "    2. Open the traces       → SigNoz, or Krönika below"
	@echo "    3. Query analytics       → recent runs (tumult_analyze_store)"
	@echo "    4. Check compliance      → DORA evidence (tumult_compliance)"
	@echo "    5. Query ChaosGraph      → faults, sub-graph, coverage gaps"
	@echo "  Also try the 'Safety guardrail' card — an auto-halt run (Halted)."
	@echo "=================================================================="
	@sh scripts/ui-up.sh --hints

demo-check: demo-base demo-env
	$(COMPOSE_DEMO) build
	$(COMPOSE_DEMO) $(DEMO_UP)
	@COMPOSE_DEMO="$(COMPOSE_DEMO)" bash scripts/demo-check.sh --mode full

# The web UI (Krönika) with demo data. The script writes the three
# KRONIKA_* values to .env when they are missing, and prints the address.
ui:
	@sh scripts/ui-up.sh

# The way back in when the password of admin is lost: the demo data goes,
# and admin signs in with the password of .env again.
ui-reset:
	@sh scripts/ui-up.sh --reset

# Krönika is one project with the demo, so this stops both.
ui-down:
	$(COMPOSE_DEMO) down

# UI table-stakes smoke: needs a running tumultd (see the header of
# scripts/ui-table-stakes-check.sh for the dev-daemon one-liner).
ui-check:
	@bash scripts/ui-table-stakes-check.sh

demo-proof:
	@echo "Validating Tumult's claims against the live demo (no mocks)..."
	@python3 demo/proof/validate.py

# The profile forecast too, so forecastd goes as well, with all the data of
# the stack: the demo, SigNoz and Krönika.
demo-down:
	$(COMPOSE_DEMO) --profile forecast down -v --remove-orphans 2>/dev/null || true

down:
	$(COMPOSE_FULL) --profile classic down 2>/dev/null || true

# Deletes the volumes too: the SigNoz account, dashboards and traces, and
# the data of the targets.
wipe:
	$(COMPOSE_FULL) --profile classic down -v 2>/dev/null || true

status:
	$(COMPOSE_FULL) ps 2>/dev/null || $(COMPOSE_TARGETS) ps

reset: wipe up

logs:
	$(COMPOSE_FULL) logs -f

# Keep backwards compat
infra-up: up
infra-down: down
infra-status: status
infra-reset: reset

# ── Extract SSH test key from container ────────────────────────

ssh-key:
	docker cp $$($(COMPOSE_TARGETS) ps -q sshd):/test_key /tmp/tumult-test-key
	chmod 600 /tmp/tumult-test-key
	@echo "SSH test key saved to /tmp/tumult-test-key"
	@echo "Test: ssh -p 12222 -i /tmp/tumult-test-key -o StrictHostKeyChecking=no tumult@localhost uname -a"

# ── Testing ────────────────────────────────────────────────────

test:
	cargo test --workspace

e2e: build up
	@echo "Running e2e tests against Docker infrastructure..."
	TUMULT_PG_HOST=localhost TUMULT_PG_PORT=15432 TUMULT_PG_USER=tumult TUMULT_PG_PASSWORD=tumult_test TUMULT_PG_DATABASE=tumult_test \
	TUMULT_REDIS_HOST=localhost TUMULT_REDIS_PORT=16379 \
	TUMULT_KAFKA_BOOTSTRAP=localhost:19092 \
	OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:14317 \
	cargo test --workspace -- --ignored e2e 2>&1
	@echo "E2E tests complete. Check SigNoz at http://localhost:3301"

# Mutation tests of the Rust lines changed since origin/main. Needs
# cargo-mutants (cargo install cargo-mutants --locked). One crate:
#   make mutants ARGS="-p tumult-core"
mutants:
	bash scripts/mutants.sh origin/main $(ARGS)

# ── Quality ────────────────────────────────────────────────────

# The clippy lints are in [workspace.lints] of Cargo.toml.
lint:
	cargo fmt --all -- --check
	cargo clippy --all-targets --all-features -- -D warnings

# demo/app, demo/control-panel and demo/traffic are cargo workspaces of
# their own, so `lint` and `test` do not reach them. Their tests need no
# docker and no demo stack (`make demo-check` is the stack). A target
# directory set in CARGO_TARGET_DIR is used for all three.
DEMO_CRATES = demo/app demo/control-panel demo/traffic

demo-test:
	@set -e; for crate in $(DEMO_CRATES); do \
	  echo "== $$crate"; \
	  cargo fmt --manifest-path $$crate/Cargo.toml --all -- --check; \
	  cargo clippy --manifest-path $$crate/Cargo.toml --locked --all-targets -- -D warnings; \
	  cargo test --manifest-path $$crate/Cargo.toml --locked; \
	done

# The checks of the CI jobs Format, Test, Demo crates, Cargo Deny and
# Documentation checks and the SQL lint (scripts/test-quality-gates.py keeps
# them equal to ci.yml), then the mutation tests of the changed lines. It
# installs no tools: it needs cargo-nextest, cargo-machete, cargo-deny,
# cargo-mutants, protoc, the chromium of Playwright
# (npm --prefix web exec -- playwright install chromium) and sqlfluff
# (python3 -m venv .quality-venv, then
# .quality-venv/bin/pip install -r requirements-quality.txt).
TARGET_DIR = $(abspath $(or $(CARGO_TARGET_DIR),target))

precommit:
	npm --prefix web run build
	$(MAKE) lint
	cargo check -p tumult-lake --no-default-features
	cargo machete --with-metadata
	cargo nextest run --all-features
	cd web && TUMULT_BIN=$(TARGET_DIR)/debug/tumult npm run test:report
	cd web && TUMULT_BIN=$(TARGET_DIR)/debug/tumult \
	  TUMULTD_BIN=$(TARGET_DIR)/debug/tumultd npm run test:live
	cargo test -p tumult-ingest --test otap_proto_drift -- --ignored
	$(MAKE) demo-test
	cargo deny check advisories
	cargo deny check
	python3 scripts/check-docs.py
	python3 scripts/check-kronika-pages.py
	python3 scripts/check-citations.py
	python3 scripts/check-prose.py
	python3 scripts/check-sql-quoting.py
	.quality-venv/bin/sqlfluff lint docker/init-postgres.sql
	.quality-venv/bin/sqlfluff lint --config .sqlfluff-corpus */tests/golden/sql-corpus.sql
	$(MAKE) mutants

build:
	cargo build --release -p tumult-cli

clean:
	cargo clean
	$(COMPOSE_FULL) --profile classic down -v 2>/dev/null || true

# ── topology / compliance-lineage demo proofs (single demo env) ──
demo-topology: ## Run all 5 topology/compliance proof runs against the demo stack
	bash scripts/demo-topology.sh all

demo-topology-%: ## Run one topology proof (1=green, 2=break, 3=recommend loop, 4=autopilot, 5=pre-flight)
	bash scripts/demo-topology.sh $*
