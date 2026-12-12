#!/usr/bin/env sh
set -eu
cd "$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)"
if ! docker buildx version >/dev/null 2>&1; then
  printf 'The lab image needs Docker BuildKit (the buildx plugin).\n' >&2
  printf 'Install it: Docker Desktop has it; on Linux add the docker-buildx-plugin or docker-buildx package.\n' >&2
  exit 1
fi
docker compose up -d --build --wait --wait-timeout 120
printf '\nTumult Chaos Lab is ready.\n'
printf 'Open http://localhost:%s (or LAB_PORT from .env).\n' "${LAB_PORT:-8089}"
printf 'Choose a lesson; add an OpenAI or Claude key in AI settings when you want tutoring.\n'
