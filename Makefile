# Tumult — development commands
#
# Usage:
#   make up              Start chaos targets + SigNoz observability
#   make up-targets      Start chaos targets only (PostgreSQL, Redis, Kafka, SSH)
#   make up-observe      Start observability only (SigNoz + OTel Collector)
#   make demo            Start the demo, the web UI, SigNoz and the learn labs as one stack and print the addresses (SIGNOZ=0 leaves SigNoz out)
#   make demo-stop       Stop the demo stack and keep its data
#   make demo-reset      Delete all the data of the demo stack and start it again (lost password)
#   make demo-down       Stop the demo stack and delete all its data
#   make demo-check      Delete all the data of the demo stack, start it again and check it
#   make mcp-token       Make a token for your own AI agent, for tumult-mcp of the demo
#   make lab-reset LAB=chaos   Start one learn lab of the demo stack again from new; Krönika keeps its runs
#   make lab-check       Delete all the data of the demo stack, start it again and check every learn lab
#   make ui, ui-down, ui-reset   The same as demo, demo-stop and demo-reset
#   make down            Stop the lab and keep its data
#   make wipe            Stop the lab and delete its data (SigNoz account, dashboards, traces)
#   make status          Show container health
#   make test            Run all Rust tests
#   make e2e             Run e2e tests (requires up)
#   make lint            Run fmt + clippy + pedantic warnings
#   make demo-test       Run fmt + clippy + tests of the demo crates
#   make precommit       Run the checks of CI, then the mutation tests
#   make build           Build release binary

# The targets are the compose project tumult-targets (its name is in the
# file), and the observability bundle joins it. Before 3.1.2 the targets
# were the project `docker`, the name of the folder: OLD_TARGETS stops
# those containers, and only those, so the new ones can take their names.
COMPOSE_TARGETS = docker compose -f docker/docker-compose.yml
COMPOSE_OBSERVE = docker compose -p tumult-targets -f docker/docker-compose.observability.yml
OLD_TARGETS = docker compose -p docker -f docker/docker-compose.yml
COMPOSE_FULL    = $(COMPOSE_TARGETS) -f docker/docker-compose.observability.yml
# The demo, Krönika (the web UI) and the learn labs are one compose project
# on one network, with the values of .env.
COMPOSE_DEMO    = docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml -f docker/docker-compose.labs.yml

.PHONY: up up-targets up-observe down wipe status reset logs \
        ssh-key test e2e mutants lint demo-test precommit build clean \
        demo demo-stop demo-reset demo-down demo-check mcp-token lab-reset \
        lab-check \
        ui-check ui ui-down ui-reset

# ── Docker Infrastructure ──────────────────────────────────────

up:
	@$(OLD_TARGETS) down 2>/dev/null || true
	$(COMPOSE_FULL) up -d
	@echo "Waiting for services to be healthy..."
	@sleep 10
	$(COMPOSE_FULL) ps
	@echo ""
	@echo "Importing SigNoz dashboards..."
	@bash docker/signoz/dashboards/import-dashboards.sh http://localhost:3301 || echo "  (some dashboards are not imported: the lines above say why. Then run 'make dashboards')"
	@echo ""
	@echo "SigNoz UI:      http://localhost:3301  (admin@tumult.local, Tumult-local-1)"
	@echo "OTLP endpoint:  http://localhost:14317"

up-targets:
	@$(OLD_TARGETS) down 2>/dev/null || true
	$(COMPOSE_TARGETS) up -d --wait --wait-timeout 120
	$(COMPOSE_TARGETS) ps

up-observe:
	$(COMPOSE_OBSERVE) up -d
	@sleep 5
	$(COMPOSE_OBSERVE) ps
	@echo ""
	@echo "SigNoz UI:      http://localhost:3301  (admin@tumult.local, Tumult-local-1)"
	@echo "OTLP endpoint:  http://localhost:14317"

# The SigNoz of the demo, on the port of SIGNOZ_PORT of .env (3301 by
# default, the port of the observability bundle too). It signs in with the
# account of the shell, then the one of .env, then the one of the bundle.
dashboards:
	@echo "Importing SigNoz dashboards..."
	@SIGNOZ_EMAIL="$${SIGNOZ_EMAIL:-$$(sed -n 's/^SIGNOZ_EMAIL=//p' .env 2>/dev/null | tail -1)}" \
	  SIGNOZ_PASSWORD="$${SIGNOZ_PASSWORD:-$$(sed -n 's/^SIGNOZ_PASSWORD=//p' .env 2>/dev/null | tail -1)}" \
	  bash docker/signoz/dashboards/import-dashboards.sh "http://localhost:$$(python3 scripts/proof/ports.py SIGNOZ_PORT)"
	@echo ""
	@echo "Open SigNoz: http://localhost:$$(python3 scripts/proof/ports.py SIGNOZ_PORT) → Dashboards"

# ── One-command demo ────────────────────────────────
# See demo/CONTRACT.md and demo/README.md. One compose project, tumult-demo,
# on one network `tumult-demo`: the demo system and Krönika.

# The one command. The script writes .env, builds and starts the whole
# stack, makes the token of tumult-mcp, runs the fault sweep once, imports
# the SigNoz dashboards and prints the addresses. Everybody signs in to
# Krönika with the password admin; DEMO_PASSWORD in .env sets another one.
# SigNoz is on by default; SIGNOZ=0 leaves it out on a small machine, and
# .env keeps that choice. A clean clone at the tag of a release pulls the
# images of tumult, tumultd and tumult-mcp of that release instead of
# building them; TUMULT_BUILD=1 builds every image.
demo:
	@sh scripts/demo-up.sh

# The smoke test of the stack. It deletes all the data of the stack and
# starts it from nothing (scripts/demo-up.sh --check), runs the sweep, the
# DR examples and the demo GameDay, and checks the Krönika of the stack.
demo-check:
	@bash scripts/demo-check.sh --mode full

# Stop every service of the stack and keep the data in its volumes.
demo-stop:
	$(COMPOSE_DEMO) --profile forecast --profile dynatrace-stand-in --profile incident-stand-ins down

# Delete all the data of the stack and start it again. The way back in when
# a password is lost: everybody signs in with the password of the demo again.
demo-reset:
	@sh scripts/demo-up.sh --reset

# Give your own AI agent a token for tumult-mcp of the running stack. It
# prints the token once, with the settings of an MCP client.
mcp-token:
	@python3 scripts/mcp-token.py

# Start one learn lab again from new: remove the services and the volumes
# that the lab table (labs/labs.json) gives the lab, and start the services
# again. The rest of the stack keeps running, and Krönika keeps every run.
#   make lab-reset LAB=chaos
lab-reset:
	@python3 scripts/lab-reset.py "$(LAB)"

# The gate of the learn labs. It deletes all the data of the stack, starts
# it from nothing, runs the lessons of each lab of the lab table, resets
# each lab, and checks that the lab runs stay apart from Demo Firm.
lab-check:
	@python3 scripts/lab-check.py

# The old names, from before the one stack. They still work.
ui: demo
ui-down: demo-stop
ui-reset: demo-reset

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
	$(COMPOSE_DEMO) --profile forecast --profile dynatrace-stand-in --profile incident-stand-ins down -v --remove-orphans 2>/dev/null || true

down:
	$(COMPOSE_FULL) down 2>/dev/null || true

# Deletes the volumes too: the SigNoz account, dashboards and traces, and
# the data of the targets.
wipe:
	$(COMPOSE_FULL) down -v 2>/dev/null || true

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

# demo/app and demo/traffic are cargo workspaces of their own, so `lint`
# and `test` do not reach them. Their tests need no docker and no demo
# stack (`make demo-check` is the stack). A target directory set in
# CARGO_TARGET_DIR is used for both.
DEMO_CRATES = demo/app demo/traffic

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
	cargo nextest run --all-features --no-fail-fast
	cd web && TUMULT_BIN=$(TARGET_DIR)/debug/tumult npm run test:report
	cd web && TUMULT_BIN=$(TARGET_DIR)/debug/tumult \
	  TUMULTD_BIN=$(TARGET_DIR)/debug/tumultd npm run test:live
	cd scripts/mcp-conformance && npm ci --ignore-scripts && \
	  npm audit --audit-level=moderate && \
	  TUMULT_MCP_BIN=$(TARGET_DIR)/debug/tumult-mcp bash run.sh
	cargo test -p tumult-ingest --test otap_proto_drift -- --ignored
	$(MAKE) demo-test
	cargo deny check advisories
	cargo deny check
	cargo deny --manifest-path demo/app/Cargo.toml check advisories
	cargo deny --manifest-path demo/traffic/Cargo.toml check advisories
	python3 scripts/check-docs.py
	python3 scripts/check-kronika-pages.py
	python3 scripts/check-citations.py
	python3 scripts/check-prose.py
	python3 scripts/check-sql-quoting.py
	python3 scripts/check-toon-reader.py
	.quality-venv/bin/sqlfluff lint docker/init-postgres.sql
	.quality-venv/bin/sqlfluff lint --config .sqlfluff-corpus */tests/golden/sql-corpus.sql
	$(MAKE) mutants

build:
	cargo build --release -p tumult-cli

clean:
	cargo clean
	$(COMPOSE_FULL) down -v 2>/dev/null || true

# ── topology / compliance-lineage demo proofs (single demo env) ──
demo-topology: ## Run all 5 topology/compliance proof runs against the demo stack
	bash scripts/demo-topology.sh all

demo-topology-%: ## Run one topology proof (1=green, 2=break, 3=recommend loop, 4=autopilot, 5=pre-flight)
	bash scripts/demo-topology.sh $*
