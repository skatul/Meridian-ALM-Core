#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
set -euo pipefail

chmod +x .githooks/pre-commit .githooks/commit-msg .githooks/pre-push
git config core.hooksPath .githooks
echo "Configured Git hooks for Meridian ALM Core."

