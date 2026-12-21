#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# Create the 5-axis GitHub label taxonomy for the selected Vlie repository.
# Run once: bash .github/setup-labels.sh

set -euo pipefail

REPO="${1:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}"

echo "Creating Axis 1 (type:*) labels..."
gh label create "type:design"          --repo "$REPO" --color "006b75" --description "Architectural decision, planned feature, or diagnostic group" --force
gh label create "type:bug"             --repo "$REPO" --color "d73a4a" --description "Live verified defect" --force

echo "Creating Axis 2 (area:*) labels..."
gh label create "area:parser"          --repo "$REPO" --color "1d76db" --description "Lexer, parser, CST, token cache, and formatting" --force
gh label create "area:resolve"         --repo "$REPO" --color "0052cc" --description "Name resolution, imports, scopes, and JPMS modules" --force
gh label create "area:types-infer"     --repo "$REPO" --color "5319e7" --description "Type representation, inference, overloads, and smart casts" --force
gh label create "area:cfg-flow"        --repo "$REPO" --color "7057ff" --description "CFG, dataflow, exhaustiveness, and exceptions" --force
gh label create "area:diagnostics"     --repo "$REPO" --color "e99695" --description "Compiler parity, advisory diagnostics, and suppression" --force
gh label create "area:refactoring"     --repo "$REPO" --color "f9d0c4" --description "Quick fixes, code actions, refactorings, and conversion" --force
gh label create "area:lsp"             --repo "$REPO" --color "0e8a16" --description "LSP 3.18 server, navigation, completion, and inlay hints" --force
gh label create "area:cli-daemon"      --repo "$REPO" --color "008672" --description "CLI, vlied daemon, worktrees, MCP, and agent skills" --force
gh label create "area:extensions"      --repo "$REPO" --color "d4c5f9" --description "WASI plugins, Starlark rules, and companion languages" --force
gh label create "area:project"         --repo "$REPO" --color "fef2c0" --description "Build-tool sync (Maven/Gradle/KMP) and project model" --force
gh label create "area:store-perf"      --repo "$REPO" --color "c5def5" --description "Salsa, VFS, LMDB persistent store, and performance" --force
gh label create "area:testing"         --repo "$REPO" --color "bfdadc" --description "Gold harness, oracle, corpus, and benchmarks" --force
gh label create "area:editors"         --repo "$REPO" --color "c2e0c6" --description "Editor plugins, grammars, packaging, and release" --force

echo "Creating Axis 3 (lang:*) labels..."
gh label create "lang:java"            --repo "$REPO" --color "b07219" --description "Java-specific scope" --force
gh label create "lang:kotlin"          --repo "$REPO" --color "7f52ff" --description "Kotlin-specific scope" --force
gh label create "lang:polyglot"        --repo "$REPO" --color "ededed" --description "Cross-language (Java + Kotlin) or language-agnostic" --force

echo "Creating Axis 4 (priority:*) labels..."
gh label create "priority:critical"    --repo "$REPO" --color "b60205" --description "Blocks foundation or causes crashes/corruption" --force
gh label create "priority:high"        --repo "$REPO" --color "d93f0b" --description "High-impact parity, correctness, or workflow milestone" --force
gh label create "priority:medium"      --repo "$REPO" --color "fbca04" --description "Standard planned work or minor defect" --force
gh label create "priority:low"         --repo "$REPO" --color "0e8a16" --description "Polish, opt-in advisories, or deferred track" --force

echo "Creating Axis 5 (track:*) labels..."
gh label create "track:foundation"     --repo "$REPO" --color "006b75" --description "Core engine hygiene, Salsa, config, and suppression" --force
gh label create "track:java-parity"    --repo "$REPO" --color "d93f0b" --description "Java 8-27 compiler parity and core Java advisories" --force
gh label create "track:kotlin-parity"  --repo "$REPO" --color "7f52ff" --description "Kotlin K2 parity, KMP, quick fixes, and advisories" --force
gh label create "track:plugins"        --repo "$REPO" --color "a371f7" --description "WASI packs, Lombok/Kotlin plugins, and Starlark rules" --force
gh label create "track:daemon-agent"   --repo "$REPO" --color "1f883d" --description "vlied daemon, worktrees, agentic CLI, MCP, and skills" --force
gh label create "track:perf-and-scale" --repo "$REPO" --color "0969da" --description "Benchmarks, persistent store, memory, and sync speed" --force
gh label create "track:editors"        --repo "$REPO" --color "bf8700" --description "LSP, formatter, refactorings, editor plugins, conversion" --force
gh label create "track:deferred"       --repo "$REPO" --color "6e7781" --description "Explicitly deferred track (JVM bytecode compiler)" --force

echo "Done. All 30 labels are configured."
