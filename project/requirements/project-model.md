---
artifact: requirements
topic: project-model
revised: 2026-12-31
---

# Project Model requirements

## REQ-0669

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-tests/tests/it/trust_cli.rs]

When the CLI refuses an invocation because the target workspace is
untrusted, it MUST exit with status code `2`.

A dedicated non-zero exit code lets callers and scripts distinguish a
workspace-trust refusal from diagnostic findings and other errors.

## REQ-0678

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-sync-inputs-tests/tests/inputs.rs,
  tests/crates/vlied-tests/tests/it/daemon_host_contract.rs,
  tests/crates/vlie-corpus-tests/tests/project_contracts_api.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/flight.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/run.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/inspection.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/raw_files.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/run_contract.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/selection.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/storage.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_sync.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/concurrency.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness/settings.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/run_record.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/snapshot.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-inputs-tests/tests/contracts/references.rs,
  tests/crates/vlie-sync-inputs-tests/tests/maven_options.rs,
  tests/crates/vlie-sync-inputs-tests/tests/contracts/hashes.rs,
  tests/crates/vlie-sync-inputs-tests/tests/hashes.rs,
  tests/crates/vlie-tests/tests/it/trust_cli.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs]

When a trusted workspace's build files have changed since its last sync,
or its model lacks hashes or has a lower model feature level than the
running sync, a CLI or MCP call MUST synchronize the project model
before answering, unless the caller explicitly requests skipping the
sync. A stale model without a selectable build tool MUST retain the
stale notice and be used without starting a sync worker.

For a Maven or Gradle project with a build descriptor and no model,
`vlie check` MUST attempt the first sync if the workspace is trusted.
Otherwise it MUST issue the sync hint on stderr and proceed with an
incomplete classpath. `--no-sync` skips both the sync and the hint.

The comparison MUST include linked build files and every locally
referenced Maven parent POM, including parents with custom filenames
outside the workspace.

Automatic re-synchronization ensures that non-interactive CLI and MCP
callers immediately observe updated classpaths and dependencies after
build-file edits (such as changes to `build.gradle.kts` or `pom.xml`)
instead of analyzing against a stale project model.

## REQ-0756

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [editors/neovim/test/spec/trust.lua,
  editors/neovim/test/spec/unit.lua,
  editors/vim/coc-vlie/test/lookup.test.ts,
  editors/vscode/test/lookup.test.ts,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/trust.rs,
  tests/crates/vlie-project-model-tests/tests/it/project_trust_path_helpers.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/driver.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/nested.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/trust_gate.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/trust_cli.rs]

Vlie MUST NOT run a workspace's build scripts from the CLI, the MCP
server, the daemon, or the language server until the user has trusted
that workspace. Editor plugins MUST NOT perform project-pinned or system
executable discovery in an untrusted workspace.

Project sync invokes repository-controlled build executables such as
`gradlew` or `mvnw`, which run arbitrary code from the repository;
enforcing the trust gate inside Vlie itself protects CLI users, agents,
and editors that do not provide their own workspace-trust prompt.

## REQ-0757

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-tests/tests/it/script_cli.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/window.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/trust_gate.rs,
  tests/crates/vlie-tests/tests/it/trust_cli.rs]

When a call needs a sync in a workspace the user has not trusted, Vlie
MUST refuse it immediately with a message that names what grants trust
to that caller and, where the call has one, the option that proceeds
without a sync. It MUST NOT name an option the caller lacks.

Refusing immediately across both CLI and MCP rather than blocking on an
interactive prompt or MCP `input_required` ensures non-interactive
callers never hang and learn every path forward they have directly from
the refusal; on the CLI, this refusal exits with code 2.

## REQ-0758

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/base/vlie-core/src/path.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugin.rs,
  tests/crates/vlie-extension-starlark-tests/tests/it/starlark_plugins.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/trust.rs,
  tests/crates/vlie-project-model-tests/tests/it/project_trust_canonicalization.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/confined_configuration.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/trust_gate.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs,
  tests/crates/vlie-tests/tests/it/trust_cli.rs]

Trust the user grants to a workspace MUST hold for every later CLI, MCP,
and daemon call on that workspace and MUST NOT extend to any other
workspace. During a sync of the trusted root, trust covers every nested
build inside that root, whether or not the outer build references it,
that crosses no VCS root of its own; it never covers a build outside the
root, whether reached through `..` or a symbolic link.

Vlie MUST support granting workspace trust without executing a build
tool. Vlie MUST ignore a trust list inside the workspace and reject
grants and revocations there, including when a symbolic link followed by
a parent directory component resolves into the workspace.

Recording consent per workspace—keyed by its canonical resolved root
path—and sharing it across non-editor surfaces allows automated callers
to proceed without re-prompting while preventing unapproved build-script
execution in any other repository. Editor-level workspace trust remains
a separate grant managed by the editor client.

## REQ-0996

- class: functional
- status: approved
- revised: 2026-12-09
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_discovery_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/retry_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/wrapper_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/invocation_contract.rs]

When a Gradle model run writes no model and fails on a Java virtual
machine (JVM) outside the Java versions the build's Gradle release runs
on, `vlie sync` MUST run the model again once on the newest installed
Java Development Kit (JDK) inside that range.

An old Gradle on a new JVM fails in ways that name no version, as Gradle
6.0.1 on Java 25 fails with
`Could not initialize class org.codehaus.groovy.classgen.Verifier`, so
the sync can't wait for Gradle's message to say which JVM to use.

## REQ-1125

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Vlie MUST NOT statically interpret Gradle or Maven build files to
resolve a project model; the build tool reports its own resolved model.

## REQ-1126

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-tests/tests/it/trust_cli.rs]

In an untrusted workspace, or in the language server unless `vlie.sync`
is explicitly set to `"automatic"` for a trusted workspace, Vlie MUST
NOT run `vlie sync` automatically after a build file changes.

## REQ-1127

- class: functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests:
  [tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/refinement.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-project-model-tests/tests/kotlin_schema.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/incremental_tests.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/run.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/model_file.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/run_contract.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compilations.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_model_discovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model.rs]

The `.vlie/project.json` schema MUST carry a `version` field and stay
forward-compatible. Each successful sync MUST record the writer release
and a model feature level that increases when sync records new fields.
An absent level means zero.

A model that fails the validation the reader applies MUST NOT be
written: the write fails naming the broken rule and the module, so a
sync never reports success for a model nothing can load.

## REQ-1128

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

When `vlie sync` fails and writes no usable model, it MUST exit with a
non-zero status and an actionable message.

## REQ-1129

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_integration_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/resolution_output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_integration_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/java_classpath_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/resolution_output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/resolution_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/sync-models/gradle-basic/,
  tests/crates/vlie-tests/tests/it/sync_cli.rs]

When some modules fail to sync, `vlie sync` MUST warn once per failed
module and write the modules that succeeded.

## REQ-1130

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/workspace/vlie-sync-core/src/options.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/toolchain.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/sync.rs,
  crates/workspace/vlie-sync-dispatch/src/sync/mod.rs]

When the build tool exceeds its timeout, `vlie sync` MUST kill the build
process and report the timeout. Explicit and automatic syncs MUST use
the workspace `[sync].timeout_secs` setting when supplied, with a
per-run flag override.

## REQ-1131

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/jdk.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs,
  crates/workspace/vlie-sync-dispatch/src/sync/mod.rs]

When no JVM is available, `vlie sync` MUST ask the user for JDK 17 or
later or a `JAVA_HOME` setting.

## REQ-1132

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/build_state.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_staleness_race.rs,
  tests/crates/vlie-lsp-tests/tests/it/watch_public.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/main.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/regular_file.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/inspection.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_sync.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs,
  tests/crates/vlie-tests/tests/it/trust_cli.rs,
  tests/crates/vlie-sync-inputs-tests/tests/contracts/hashes.rs,
  tests/crates/vlie-sync-inputs-tests/tests/hashes.rs,
  tests/crates/vlie-sync-inputs-tests/tests/contracts/input_hash.rs,
  tests/crates/vlie-sync-inputs-tests/tests/freshness.rs,
  tests/crates/vlie-sync-inputs-tests/tests/input_hash.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When a build file changes after the last sync or a model lacks current
sync information, Vlie MUST report the info diagnostic "Project model is
stale. Run `vlie sync`."

## REQ-1134

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-model-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/ant.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compiler.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/generated.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom_models.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/processor_availability.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs]

Maven sync MUST mark a source root that a source generator or annotation
processor populates as `generated: true` in the written model. A
directory of hand-written sources that a build plugin adds, such as
`src/main/kotlin`, MUST NOT be marked: refactorings refuse a generated
file, and configurable diagnostics are off in one.

## REQ-1135

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-model-tests/tests/it/project_config_loading_contract.rs]

A file's unqualified type lookups MUST resolve against its own module's
source roots, the modules that module depends on, and its classpath, not
against every source file in the tree.

## REQ-1138

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-model-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/reactor.rs]

Maven sync MUST discover every module a multi-module reactor lists when
it runs on a modern JDK.

## REQ-1139

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/wrapper_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs]

When the build wrapper is not executable, `vlie sync` MUST set its
executable bit, warn, and retry.

## REQ-1140

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-config-tests/tests/it/sync.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/download.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/sync.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/process.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/download_reports.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/environment_contract.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/network_settings.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/redact.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/private_network.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/template.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/crates/vlie-tests/tests/it/private_network.rs]

When the network is unavailable during sync, `vlie sync` MUST suggest
`vlie sync --offline` or building the project once. Explicit and
automatic syncs MUST use workspace `[sync]` offline mode and build
arguments, with per-run flag overrides. Changing the table MUST make the
model stale.

A failed download MUST be reported with its host, whether the proxy, the
credentials, the certificate, or a missing artifact failed it, and the
settings file that applies. No message, record, or log of a sync may
contain a credential.

## REQ-1141

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/workspace/vlie-sync-core/src/options.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/inspection.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs]

When no build wrapper or system build tool is found, `vlie sync` MUST
suggest `gradle wrapper` or a Maven installation.

## REQ-1142

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs]

When the build script fails, `vlie sync` MUST show the first relevant
lines of the build tool's standard error.

## REQ-5870

- class: functional
- status: approved
- revised: 2026-12-06
- verification: behavioural
- tests: [crates/frontend/vlie-declaration-resolution/src/import_map.rs]

When the model `vlie sync` writes lists a compilation's class path, Vlie
MUST NOT resolve a class for that compilation from an archive the list
doesn't name, so micronaut's `:micronaut-http-client-core` main
compilation, whose list holds no jackson-annotations, can't read
`JsonCreator$Mode` from a `buildSrc` Gradle archive that bundles it, and
reports the warning javac reports for `Resource.class`.

javac reads only the class path it's given, and a class found anywhere
else hides a diagnostic javac reports.

## REQ-6782

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

The project model MUST record, for a module whose Java sources the build
compiles from a module source path or patches into a module, that
placement and the module it names, as `java_module` in
`.vlie/project.json`, and bootstrap MUST place each file of such a
module in that module, because javac's module rules differ by placement:
a file patched into module `M` belongs to `M`, and only a file on a
module source path is checked for its package and its directory's module
name.

## REQ-7032

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

Published binaries and benchmark measurements MUST be built with the
`dist` profile, which carries fat LTO and one codegen unit.

## REQ-7904

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/workspace_api/apply.rs]

When the analyzer checks that a sealed type's inheritors live in the
same module, it MUST know the module each file belongs to.

## REQ-7910

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

Checking whether an imported class file is corrupt MUST NOT re-read and
re-parse a loadable class for each import.

## REQ-7912

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests:
  [crates/frontend/vlie-declaration-visibility/src/archive_views.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/patched_classes.rs]

A class Vlie reads from class files MUST be one type, named by its
binary name, in every compilation that sees it, whichever archive or
Java Development Kit (JDK) platform each compilation reads it from, so
that a value of the class passed from one compilation's declaration to
another's code is assignable to the same class there.

javac compiles each compilation on its own and reads another module's
signatures by name, so a class's name means one class to each
compilation. When Vlie gave a class two types by the archive it came
from, caffeine's `FakeTicker` stopped being a guava `Ticker`, byte-buddy
reported `'TypePool' cannot be converted to 'TypePool'`, and
error-prone's `check_api` read JDK 21's `JavacTool` as no JDK 25
`JavaCompiler`.

## REQ-7913

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs,
  tests/crates/vlie-inference-tests/tests/it/body_inference.rs,
  tests/diagnostics/java/11-call-application/PolymorphicSignatureInvocation_foreign_stub_negative.java,
  tests/diagnostics/java/13-overriding-and-inheritance/NotAnOverride_platform_class_over_foreign_stub.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_other_compilation_platform_stub_negative.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_other_compilation_kotlin_expression_body_negative.java]

Where several archives or Java Development Kit (JDK) platforms hold a
class, the members, supertypes, annotations and module of the class that
a file's analysis reads MUST come from the copy its compilation reads
first: its own platform's, which hides every other platform, and else
the first archive in its classpath's order, then an archive its module
doesn't list in the pool's order; an archive another compilation of its
module lists and it doesn't is never read. A workspace source
declaration that another compilation compiles MUST likewise yield to a
platform class of the same binary name, in the reading compilation's own
sources and in the member signatures and supertypes it reads from that
compilation's declarations, unless the declaration patches a platform
module or its module compiles the platform itself; the compilation that
compiles the declaration reads the declaration.

javac's `ClassFinder` searches the platform classes and then the class
path in order and takes the first copy it finds. disruptor builds on JDK
21, where `sun.misc.Unsafe` isn't deprecated for removal, and
junit-framework's compilations read `org.jspecify` from the jspecify
module and not from the copy the gradle-api jar bundles. Another
compilation's classes reach javac as its class output on the class path,
so netty's `common` reads the JDK's `MethodHandle` over the methodless
stub of its `varhandle-stub` dependency, and `transport-sctp`'s tests
read the JDK's `com.sun.nio.sctp` classes in the signatures of main's
classes, which main compiles against its own stubs.

## REQ-7930

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/03-imports-and-packages/UnresolvedImport.java,
  tests/diagnostics/java/03-imports-and-packages/UnresolvedImport_002.java]

Each archive a compilation's javac arguments name on `--module-path`,
either directly or as a child of a directory on the module path, MUST be
read by that compilation and ranked before the archives of its recorded
class path, even when its recorded class path omits those archives and
another compilation of the same module lists them on its class path.

javac searches the module path through `ModuleFinder` before
`ClassFinder` searches the class path, and code in the unnamed module
reads every module rooted by `--add-modules=ALL-MODULE-PATH`. Passing a
dependency solely on `--module-path` in a main compilation while a test
compilation lists it on the class path MUST NOT hide that archive from
the main compilation or produce spurious `J03001` unresolved-import
diagnostics.

## REQ-7931

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries/classpath.rs,
  crates/frontend/vlie-binary-archives/src/jar.rs,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_annotation_element.java,
  tests/diagnostics/java/30-deprecation-and-opt-in/DeprecatedApiUse_anonymous_class_field_argument_negative.java,
  tests/layers/types/java/PolymorphicSignatureReleaseEight.java,
  tests/crates/vlie-name-resolution-tests/tests/it/patched_classes.rs,
  tests/crates/vlie-workspace-tests/tests/it/kotlin_compilations.rs,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_other_compilation_platform_stub_negative.java]

The JDK classes, members and annotations that Java files of a
compilation compiling with `--release N` read MUST be those of release
`N`, whatever release another compilation of the workspace names and
whether or not a compilation of the workspace compiles without one.
Kotlin files of a JVM compilation MUST read release `N` only when
kotlinc passes `-Xjdk-release=N`, and otherwise MUST read the
compilation's toolchain JDK (or the host JDK image when no alternate
toolchain is readable), independent of `javac`'s `--release`. A
workspace source declaration that a release omits from the platform,
such as a `VarHandle` stub at release 8, remains available to that
compilation. A class present on that platform takes precedence over
another compilation's output both in imports and in the signatures and
supertypes read from that output.

javac's `--release N` reads the platform from `ct.sym` at `N`
(`JDKPlatformProvider`), so `new Locale("ja", "JP")` and `new URL(spec)`
are deprecated at release 21 and not at 17, and `Deflater.getTotalIn()`
only from 25. jetty compiles at release 17 beside modules that state no
release, and Vlie read the JDK 25 image for every file, so it reported
`J30002` on those calls where javac reports none.

## REQ-7932

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [crates/frontend/vlie-declaration-visibility/src/archive_views.rs,
  tests/diagnostics/java/27-version-gates/PreviewApiDisabled.java,
  tests/diagnostics/java/27-version-gates/PreviewApiDisabled_preview_enabled_negative.java,
  tests/crates/vlie-name-resolution-tests/tests/it/patched_classes.rs]

A class an archive of a compilation's `--patch-module` holds MUST be the
copy that compilation reads, before its platform's copy of the same
class and in no other compilation.

javac puts a patch's content into the module it names, ahead of the
module's own classes (`Locations.PatchModulesLocationHandler`, which
`ClassFinder` searches first for a module's classes). elasticsearch
compiles `libs/core` and `libs/simdvec` at release 21 with
`--patch-module java.base=jdk21-foreign-api.jar`, a copy of the foreign
memory API without its Java 21 preview marking, so javac reports no
`is.preview` where Vlie, reading `ct.sym` at 21 alone, reported `J27019`
on every `MemorySegment` and `Arena`.

## REQ-7933

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/10-type-inference/LambdaBodyNeitherValueNorVoidCompatible_overloaded_call.java,
  tests/diagnostics/java/11-call-application/AnonymousClassConstructorNotFound_first_error_at_the_creation.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_exact_method_ref_parameters_verbose.java]

A method a class declares, in source or in a class file, MUST keep an
inherited method of its name out of a Java call's candidates only when
each of its parameters erases to the class the inherited method's
parameter erases to, compared by canonical name and never by simple
name.

javac's `Resolve.findMethod` collects every member method of the name
the site's type has, and a method hides another only by overriding it
(JLS 8.4.8, `Symbol.overrides`). jackson's
`CBORFactory.configure(CBORParser.Feature, boolean)` and its inherited
`configure(JsonParser.Feature, boolean)` name two classes called
`Feature`; compared by simple name, the first hid the second, and
elasticsearch's
`cborFactory.configure(JsonParser.Feature.STRICT_DUPLICATE_DETECTION, true)`
reported `J11002` that javac doesn't.

## REQ-8698

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/workspace/vlie-sync-dispatch/src/sync/mod.rs,
  crates/workspace/vlie-sync-core/src/options.rs,
  crates/workspace/vlie-sync-maven/src/lib.rs,
  tests/crates/vlie-lsp-tests/tests/it/build_state.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_sync_contracts.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_integration_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/generation_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/invocation_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/failure_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/generation_failure_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure_more.rs,
  tests/crates/vlie-corpus-tests/tests/project_contracts_api.rs,
  tests/crates/vlie-tests/tests/it/sync_cli.rs]

A sync that failed partway MUST NOT be reported as synced or cached as
complete; `vlie sync --resync` discards the existing model and re-runs
the build system.

## REQ-8699

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/jvm_retry_tests.rs]

When Gradle reports that the build requires a newer JVM runtime than the
one running it, `vlie sync` MUST retry once with the smallest installed
JDK that satisfies the requirement.

## REQ-8701

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-model-tests/tests/it/model_api/config.rs,
  tests/crates/vlie-project-model-tests/tests/it/project_config_loading_contract.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested_merge.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_merge.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/resolve.rs]

The synced project model SHOULD store each distinct dependency jar once
in a shared pool referenced by module, with the same source roots and
per-module jar sets once references are resolved.

## REQ-8702

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/resolution_input_tests.rs]

Gradle sync SHOULD skip classpath and source JAR resolution for modules
with no Java or Kotlin source roots, no existing unanalyzed compiler
output, and no source-bearing compile task writing a declared unanalyzed
output, recomputing the skip on every sync and never skipping a module
other modules depend on through project dependency edges. For a
source-less standard source-set module, those edges MUST use selected
variant metadata without resolving external archives or source
attachments.

## REQ-8704

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/daemon/upgrade.rs]

On a directory where it finds neither a Maven, Gradle, nor Bazel build,
`vlie sync` MUST fail, reporting that it found none, and write no
project model, because it reads no other build tool, such as Ant.

## REQ-8720

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-model-tests/tests/confined_discovery.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/convention.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_model_discovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model.rs]

Convention detection MUST find Maven and Gradle standard source layouts
from the filesystem alone, without executing or parsing build files, and
fall back gracefully when no convention matches.

## REQ-8721

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/workspace/vlie-sync-maven/src/lib.rs,
  tests/crates/vlie-compiler-options-tests/tests/javac_options.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_model_discovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/recovery.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/processor_availability.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom_models.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/generated.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compiler.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compilations.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/resolution_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/resolution_output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/kotlin_model.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/java_classpath_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/resolution_output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/output_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/contracts/model_tests.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/compiler_tests.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_public/scope.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/selection.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/nested_discovery.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/nested.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/mod.rs,
  tests/crates/vlie-project-model-tests/tests/kotlin_schema.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/wrapper.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/refinement.rs,
  tests/crates/vlie-ide-tests/tests/it/portable_compilation_contract.rs]

`vlie sync` MUST extract the resolved project model from Gradle or Maven
and write its classpath, dependencies, source sets, class output
directories (`java_output`, absent when the build passes no `-d`), and
compiler options to `.vlie/project.json`, and workspace bootstrap MUST
thread each compilation's class output directory into
`vlie_salsa::Compilation`. An empty `-d` operand names the compiler
working directory. Bazel MUST record explicit `-d` paths resolved
against the execution root, including an empty operand. Synced source
roots MUST be workspace-relative and load successfully from the written
model. The bundled init script MUST compile on every supported Gradle
release running on a compatible JVM. When a Maven source generation or
annotation processor compilation phase is skipped or interrupted, sync
MUST preserve available outputs and record unavailable declared
generator outputs on their owning compilations independently of
dependency recovery. Gradle sync MUST capture the configured Android
platform SDK archive when available and mark the affected Android
compilations incomplete when the required platform is unavailable.

## REQ-8722

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-sync-dispatch-tests/tests/it/freshness.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_model_discovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/model.rs,
  tests/crates/vlie-tests/tests/it/trust_cli.rs]

When a synced workspace's recorded build-file hashes match and its model
feature level is at least the running level (or the caller passes
`--no-sync`), project loads MUST read the cached `.vlie/project.json`
without invoking the build tool again.

## REQ-8723

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlied-tests/tests/it/fmt_engine.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

On `vlie lsp`, `vlie check`, and `vlie fmt` startup, and after
`vlie sync`, the Salsa workspace MUST be populated with every Java and
Kotlin source file of the detected project.

## REQ-9502

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-project-model-tests/tests/it/model_api/detector.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/kotlin_model.rs,
  tests/crates/vlie-sync-gradle-tests/tests/it/gradle_public/kotlin_settings.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compilations.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom_models.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_detected_versions.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/versions.rs]

When a Gradle or Maven module declares a Kotlin language version, the
project model MUST use that version as the module's Kotlin target.

## REQ-9504

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/freshness.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs]

When `vlie sync` reads a single-module Maven project that has been built
since its sources and its POM last changed, it MUST NOT run a Maven
build phase.

The generated roots are already on disk, and a second build costs as
much as the first: on jackson-databind 8.7 s of the 12.6 s Maven time.

## REQ-9506

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/freshness.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs]

A person MUST be able to make `vlie sync` run a Maven build phase on a
project it would not build.

Whether a project was built is judged from file times, which a restored
or copied tree can mislead.

## REQ-9509

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-workspace-tests/tests/it/workspace_api/apply_placement.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_layout_claims.rs,
  tests/crates/vlie-workspace-tests/tests/it/source_paths.rs,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_sibling_source_path.java,
  tests/diagnostics/java/06-resolution/UnresolvedTypeRef_own_source_path_negative.java]

The workspace bootstrap MUST hold each Java file under an entry of a
build module's source path, the `-sourcepath` or `--source-path` of its
javac arguments with a relative entry resolved against the module's
directory, that no compiled source root holds, as a source path file: in
the workspace after every compiled file, assigned to the build module
and to no compilation, resolving as a type for the compiled files whose
compilation has the entry on its source path or depends on one that has,
reporting no diagnostic of its own and skipped by the checks that
compare compiled files. javac compiles only the files it is given and
reads a source path file only when it looks a class up by the file's
path (`JavaCompiler.complete`). A compilation whose own javac arguments
name another source path than its module's MUST look classes up on its
own and in the order of its entries, and one given an empty source path
or none MUST find no class of its siblings' source paths, so Guava's
module descriptor, which the `compile-java9` execution compiles with
`-sourcepath src`, reports no J25047.

## REQ-9511

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/freshness.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/sync-models/maven-reactor/]

When `vlie sync` reads a Maven project that has not been built since its
sources and its POM last changed, it MUST run, in each module, every
plugin execution the build binds to the phases up to
`process-test-sources` before it reads that module's generated roots.

Generated roots stay empty until their generators run, and a missing
generated type is a permanent false positive.

## REQ-9512

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/compilations.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/freshness.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs]

When `vlie sync` reads a Maven project that has not been built since its
sources and its POM last changed, it MUST compile the main and test
sources of each module that runs an annotation processor.

A processor writes its output only while javac runs, so its generated
roots stay empty without a compile.

## REQ-9514

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs]

When `vlie sync` runs with `--offline`, it MUST run every Maven command
it starts in offline mode.

The sync advises `--offline` after a network failure, and today the flag
reaches only Gradle.

## REQ-9515

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-corpus-tests/tests/project_contracts_api.rs]

`vlie sync` MUST state in its output each Maven run it starts, with the
goals and phases it ran and how long it took, and whether it compiled
the project's sources and, where it did, how long the compile took.

A sync that spent 22 s compiling and one that spent 22 s reading the
model look the same from outside, and only per-run figures show which
run to make faster.

## REQ-9516

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs]

When `vlie sync` reads a Maven project and the user did not explicitly
request a build, it MUST NOT compile a module that runs no annotation
processor.

Compiling a module without annotation processors produces nothing that
Vlie's project model reads and adds avoidable latency to workspace
synchronization.

## REQ-9518

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/raw_files.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/compilation_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/ant.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/build.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/effective.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/pom_models.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/recovery.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/toolchain.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/tree.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/unpacked.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/version.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/effective_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/failure.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/recovery_public.rs,
  tests/sync-models/maven-reactor/]

`vlie sync` MUST read a Maven project's effective POM and the compile
and test classpaths of every module in one Maven run, and where that run
writes no classpath for a module, in one more Maven run that starts no
lifecycle phase.

For archives in Maven's evaluated local repository, including custom
`settings.localRepository` directories, sync MUST derive coordinates
relative to that repository and represent reactor sibling archives as
module and compilation edges. It MUST retain the real coordinates of
external archives in the repository.

Each stock Maven invocation starts a Java virtual machine and rebuilds
the project model, adding startup overhead per extra run. When a
lifecycle plugin fails on a parent POM, Maven skips descendant modules,
so a single fallback invocation that runs no lifecycle phase is required
to recover the missing module classpaths. The model run also writes each
module's dependency tree, which resolves no archive. That one more run
resolves each module's transitive classpath, and reactor siblings are
module edges, never resolved as artifacts, so an unbuilt sibling
SNAPSHOT never drops a module's transitive jars. The sync MUST read the
effective POM also where `maven-dependency-plugin` 2.x, the default of
Maven 3.6, appends its tree to the POM's file, because its `tree` goal
takes the `output` property of `help:effective-pom` as its own. A POM
that is valid XML MUST be read whole, whatever comments follow its root
element.

## REQ-9519

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/impact_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/incremental_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/mod.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_policy.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_kotlin_sync.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_public/scope.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_sync.rs,
  tests/crates/vlie-workspace-tests/tests/it/bazel_bootstrap.rs]

`vlie sync` MUST import a Bazel workspace's Java and Kotlin targets by
running Bazel with an aspect, leaving build resolution to Bazel, and
write the resulting targets to `.vlie/project.json` in the same project
model used for Maven and Gradle.

Vlie MUST NOT parse `BUILD` files directly to resolve a Bazel project
model, because static parsing misses macros, generated sources, and
toolchain-provided compiler options.

When a compatible complete Bazel model exists, sync MUST query the
reverse dependencies of changed BUILD packages and the packages that
transitively load changed `.bzl` files, and re-extract affected targets.
The merged model MUST match a full extraction of the same workspace and
import scope. A full extraction is required when the affected set cannot
be established reliably.

## REQ-9520

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/actions_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/artifact_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/mod.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_kotlin_sync.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_public/scope.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_sync.rs,
  tests/sync-models/bazel-basic/,
  tests/crates/vlie-workspace-tests/tests/it/bazel_bootstrap.rs]

For each imported Bazel Java or Kotlin target, the synced project model
MUST record the sources, class paths, compiler options, generated
sources, and annotation processors that Bazel passes to `javac` and
`kotlinc`.

Recording the exact compiler inputs that Bazel constructs ensures Vlie
analyzes each target against the same sources, dependencies, generated
code, and compiler flags that the build itself compiles with.

## REQ-9521

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-config-tests/tests/it/sync.rs,
  tests/crates/vlie-project-model-tests/tests/it/model_api/sync.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/mod.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_public/scope.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_sync.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/sync_dispatch_contracts/mod.rs,
  tests/crates/vlie-tests/tests/it/cli_public.rs]

`vlie sync` MUST allow limiting Bazel workspace import to a
user-supplied Bazel target pattern.

Large Bazel monorepos contain thousands of targets outside a developer's
working set; scoping sync to a target pattern keeps import time and
model size bounded to the targets being worked on.

## REQ-9522

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/actions_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/artifact_tests.rs,
  tests/crates/vlie-sync-bazel-tests/tests/it/bazel_public/contracts/mod.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_public/scope.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/bazel_sync.rs,
  tests/crates/vlie-workspace-tests/tests/it/bazel_bootstrap.rs]

`vlie sync` MUST import the Java and Kotlin compilations of Bazel
`android_library` and `android_binary` targets as plain JVM targets, and
any Android facet recorded for them MUST follow the Gradle Android facet
representation.

Importing the Java and Kotlin compilations as plain JVM targets lets
Vlie analyze Android library and application code immediately using the
existing JVM model, while keeping the Android facet consistent across
build systems.

## REQ-9523

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/freshness.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/reactor.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/freshness_public.rs]

When `vlie sync` reads a multi-module Maven project it has synced
before, with the same modules, each built since its sources and POMs
last changed, it MUST NOT run a phase later than `compile`, and where no
module depends on another, MUST NOT run a Maven build phase.

A generation pass over a large unchanged reactor repeats work whose
output is already on disk. Maven resolves a dependency on a sibling only
once the sibling's `compile` phase ran.

## REQ-9524

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-project-model-tests/tests/it/model_api/sync.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/capture_kit.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/capture_kit.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/tool.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/options.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-sync-maven-tests/tests/it/maven_public/lifecycle_tests.rs,
  tests/crates/vlied-tests/tests/it/init_output.rs]

Maven sync MUST use Maven Daemon (`mvnd`) on `PATH` when the user
explicitly enables `sync.maven.daemon`. An available daemon launcher
MUST override the project wrapper and use the same goals, batch and
offline flags, and local repository fallback as stock Maven. Without
that setting or an available daemon launcher, the existing wrapper and
system Maven selection MUST apply. The model, compiler diagnostic and
generated class capture, and failure reporting MUST retain their meaning
with either launcher, including when a warm daemon has a different
process environment from the current sync.

The opt-in permits a daemon to remain alive between syncs and may use a
Maven version different from the project's wrapper.

## REQ-1145

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/contracts/environment.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/environment_contract.rs,
  tests/crates/vlie-sync-core-tests/tests/it/sync_core_api/tool_execution.rs,
  tests/crates/vlie-sync-dispatch-tests/tests/it/private_network.rs,
  tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/private_network.rs]

A sync MUST run with the environment of the client that asked for it,
limited to the allowed variables and those `[sync] environment` names,
and MUST work behind a proxy, against a private repository, and with a
private certificate authority that the build tool's settings declare. An
editor MUST be able to add an environment file or its login shell's
environment.
