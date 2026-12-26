#!/usr/bin/env sh
set -eu
cd "$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
: "${TUMULT_TEST_BIN:?Set TUMULT_TEST_BIN to the absolute path of a Linux binary of the Tumult the lab runs}"
.venv/bin/ruff check agent scripts tests targets
.venv/bin/black --check --workers 1 agent scripts tests targets
.venv/bin/mypy agent scripts
.venv/bin/bandit -r agent scripts targets -ll
.venv/bin/python -m pytest --cov=agent --cov-report=term-missing --cov-fail-under=95
# The shared lab kit in ../labs/kit: its own config, tests and coverage floor.
.venv/bin/ruff check ../labs/kit
.venv/bin/black --check --workers 1 ../labs/kit
.venv/bin/mypy --config-file ../labs/kit/pyproject.toml ../labs/kit/labkit
.venv/bin/bandit -r ../labs/kit/labkit -ll
.venv/bin/python -m pytest ../labs/kit/tests --cov=labkit --cov-report=term-missing --cov-fail-under=95
# The labs image of the demo stack in ../labs/engine: the pinned tools, the
# labs shell, the Tour, the image and docker/docker-compose.labs.yml.
.venv/bin/ruff check ../labs/engine
.venv/bin/black --check --workers 1 ../labs/engine
.venv/bin/mypy --config-file ../labs/engine/pyproject.toml ../labs/engine/install_tools.py ../labs/engine/labs_app.py ../labs/engine/lab_setup.py ../labs/engine/tour
.venv/bin/bandit -r ../labs/engine -x ../labs/engine/tests -ll
.venv/bin/python -m pytest ../labs/engine/tests --cov=install_tools --cov=labs_app --cov=lab_setup --cov=tour --cov-report=term-missing --cov-fail-under=95
.venv/bin/pip-audit -r agent/requirements.txt
npm run lint
npm run format:check
npm test
npm audit
docker compose config --quiet
