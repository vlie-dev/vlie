---
artifact: requirements
topic: performance
revised: 2026-12-28
---

# Performance requirements

Elapsed-time targets are goals measured by manual benchmarks. CI,
nightly, and release workflows check correctness, memory and
deterministic work; latency measurement in a separate benchmark run is
tracked in [#4142](https://github.com/vlie-dev/vlie/issues/4142).

## REQ-3900

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: evaluation
- tests:
  [tests/crates/vlie-bench-interactive-tests/tests/session_api/sample.rs,
  tests/crates/vlie-bench-interactive-tests/tests/public_api/figures.rs,
  .github/workflows/lsp-budgets.yml]

Find references on a private symbol within a single file SHOULD answer
in under 20 ms.

## REQ-3901

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api/infer.rs]

Type inference for a typical function SHOULD complete in under 1 ms.

## REQ-3902

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api/format.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api/sample.rs,
  tests/crates/vlie-bench-interactive-tests/tests/public_api/command.rs,
  .github/workflows/lsp-budgets.yml]

Formatting a 1000-line file SHOULD complete in under 100 ms.

## REQ-3903

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/app/vlied/src/bench.rs]

Cold startup on a 50,000-file project with no cache SHOULD complete in
under 10 s.

## REQ-3904

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/app/vlied/src/bench.rs]

Warm startup on a 50,000-file project with a populated cache SHOULD
complete in under 2 s.

## REQ-3908

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-tests/tests/bench_api/check.rs]

`cargo xtask bench check` MUST report the minimum and the spread of its
runs for each project and warn when a project's spread exceeds 5%.

## REQ-3909

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

An `alloc-stats` span MUST count only the allocations of the threads
that entered it, so a phase's figure is the same at `--jobs 1` and
`--jobs 16`.

## REQ-3910

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlied-tests/tests/it/check_engine.rs]

Above one worker, `vlie check` MUST print stub decode as thread time and
file analysis as wall time separately, and compute lines per second
against the phase's wall time, never against `analysis - decode`.

## REQ-3912

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs,
  tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

On request, `vlie check` MUST report the time and the counted work of
each analysis phase, lexing, parsing, item tree, resolution, inference,
flow, semantic checks and diagnostic collection, as totals for the
project.

A cost added inside the single file-analysis figure today can't be
traced to the phase or the change that added it. Totals for the project
are what repeat between runs; a figure per file moves with whichever
file first forces a memoized query.

## REQ-3913

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api/edit.rs,
  tests/crates/vlied-tests/tests/it/body_edit.rs]

A benchmark MUST measure, in a probe project loaded and analyzed once,
the time to updated diagnostics and the queries re-executed in each
phase after a one-line edit inside a method body and after an edit to a
method signature.

`vlie check --file` runs a whole process around one file, so it measures
startup and not the editor path, where an edit's cost is the work Salsa
re-executes.

## REQ-3914

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api/memory.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs]

A memory measurement of `vlie check` MUST report the peak resident set,
the memory Salsa's memos hold once analysis ends, and the stub cache's
size on disk, each as its own figure.

A peak alone can't say which holder grew: jackson-databind's peak rose
from 645 MB to 690 MB on 16 workers between two recorded builds, and
nothing could say whether memos, stubs or diagnostics took the
difference.

## REQ-3915

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [crates/analysis/vlie-analysis-modules/src/module_graph/diagnostics.rs,
  tests/crates/vlie-testsuite/tests/disabled_checks.rs,
  tests/crates/vlie-testsuite/tests/folder_diagnostics.rs,
  tests/crates/vlie-runtime-tests/tests/it/counters.rs]

A diagnostic check that configuration turns off MUST NOT run, so its
counted executions are zero and it stores no memo.

Filtering a diagnostic after its check has run still pays for the check.
On jackson-databind, `--min-severity error` hid all 39,564 warnings and
left analysis at 4.99 to 5.05 s, the same as with every warning shown.

## REQ-3916

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: evaluation
- tests:
  [crates/analysis/vlie-analysis-modules/src/module_graph/diagnostics.rs,
  tests/crates/vlie-runtime-tests/tests/it/counters.rs,
  tests/crates/vlie-testsuite/tests/counts.rs,
  tests/crates/vlie-inference-tests/tests/it/body_inference.rs]

On every probe project, the executions of each diagnostic check, as the
counters of the crate that runs it count them, MUST NOT exceed the
number of constructs of the kind it inspects.

A check that runs once per construct costs what the source costs; one
that runs per pair of constructs, or again for each caller, grows faster
than the project and hides in a phase total until a large project
exposes it.

## REQ-3917

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/public_api/comparison_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/units/compare.rs,
  tests/crates/vlie-bench-tests/tests/bench_api/check.rs,
  tests/crates/vlie-runtime-tests/tests/it/phase_spans.rs]

A comparison of phase timings MUST use runs at `--jobs 1`, which leaves
the default worker count to comparisons of whole-run wall time and peak
memory.

On hikaricp the analysis phase spread 77% across five runs on 16 workers
and 4.8% on one worker, so a parallel phase this short reports its
scheduling, not its cost.

## REQ-3918

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/comparison_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/record_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/units/compare.rs,
  tests/crates/vlie-xtask-core-tests/tests/it/report_api/comparison.rs]

A benchmark comparison MUST flag a timing or memory figure as a
regression exactly when its minimum exceeds the base's minimum by more
than the largest of the base's spread, the change's spread and 5%.

A fixed 5% flags noise on a project whose own spread is 13%, and a
spread alone flags noise on a project measured on a quiet run; the
larger of the three is the smallest difference the runs can support.

## REQ-3919

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests:
  [tests/crates/vlie-xtask-core-tests/tests/it/report_api/comparison.rs]

The conformance work SHOULD keep the warm whole-run minimum within 10%
of the measurement of `main` at the point the work branched. Its peak
resident set MUST stay within 10% of the same reference on any probe
project, with every diagnostic at its default level.

The budget is chosen, not imposed: it lets hundreds of warnings and a
reworked flow and inference cost something measurable while keeping the
whole of it below what one unnoticed regression would cost.

## REQ-3920

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A reported performance or memory figure MUST name the revision, the
build profile, the machine, the worker count and the stub-cache state it
was measured with.

A figure without them can't be compared with a later one: the 645 MB
recorded for jackson-databind names no revision, so the 690 MB measured
on 2026-11-07 is a rise no change can be blamed for.

## REQ-3930

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/lsp_client_api.rs]

A server-comparison latency sample MUST start when the request's first
byte is written to the server's input and stop when the response's first
byte is read from its output, before the harness parses the message.

A clock stopped after the harness has parsed and handed off the message
charges the harness's own work to the server, and charges more of it to
a server whose answers are larger.

## REQ-3931

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/catalog.rs]

Every figure a server comparison reports MUST name the protocol event
that starts its clock and the one that stops it.

"Time to diagnostics" means a different interval to every reader until
it names the edit it starts at and the message it ends at.

## REQ-3932

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-interactive-tests/tests/session_api/tokens.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/lsp_client_api.rs]

For a request whose result is a list, such as document symbols, semantic
tokens, references or workspace symbols, a server comparison MUST also
report the time to the response's last byte.

A long list arrives over several reads, and a server that streams its
first bytes early can still keep the editor waiting for the rest.

## REQ-3933

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/driver/milestones.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

A server comparison MUST report the time from process spawn to each of
six milestones for the first opened file: the initialize answer, the
first syntax answer, the first semantic answer, the first diagnostics,
indexed, and settled.

"Time to first file" as one number hides which milestone a server
reaches early and which it reaches late: a server can list a file's
symbols in a second and resolve nothing in it for a minute.

## REQ-3934

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/driver/milestones.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

When a server comparison waits for a readiness milestone, the milestone
MUST count as reached only once every signal the server's description
names for it has arrived and a probe request has returned an answer that
passes its oracle.

JDT LS sends `ServiceReady` before its build import starts, so a wait
that ends on that status times the server as ready a whole import too
early. A log line never ends a wait, because its text differs between
servers.

## REQ-3935

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/driver.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

A cold figure in a server comparison MUST come only from runs that
deleted, before each run, every persisted state the server's description
names.

A minimum over three runs of which the second and third read the store
the first wrote is a warm figure labeled cold, and deleting only Vlie's
stub cache leaves every other server warm.

## REQ-3936

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/driver.rs]

Each server-comparison run MUST record the operating-system page-cache
state it started from and the size of the server's persisted state
before and after the run.

A run that starts with the project's files in the page cache and one
that reads them from disk are different measurements, and a store that
grows on every run is a cost the timing alone doesn't show.

## REQ-3937

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/driver/milestones.rs,
  tests/crates/vlie-bench-harness-tests/tests/units/servers.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

When a compared server persists no state between processes, a server
comparison MUST report that server's warm figure as a second request
series in the same process, and say so in the record.

java-language-server keeps its cache only in memory, so a second process
starts as cold as the first, and a "warm start" figure for it would only
repeat its cold one.

## REQ-3938

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/answers/symbols.rs]

A server comparison MUST precede each warm figure with untimed warm-up
rounds of the same requests.

A JVM-hosted server compiles its hot paths while it runs, so a warm
figure taken from its first round measures the compiler as much as the
server.

## REQ-3939

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/driver/milestones.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

A server comparison MUST report each server's build import or
project-model preparation as a figure apart from its analysis, labeled
with whether the server imported the build itself or read a model
prepared before the run.

JDT LS runs Maven and Gradle inside its startup while Vlie reads a model
`vlie sync` wrote earlier, so one startup number compares a build with a
file read.

## REQ-3940

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/session.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

A server comparison MUST run every JVM-hosted server on the same JDK
version, with the same explicit maximum heap and the same garbage
collector, all set by the comparison and named in its record.

The servers' own defaults differ, from a 2 GB heap with a throughput
collector to no heap setting at all, and an unequal heap changes both
the memory figure and the collection pauses inside every latency.

## REQ-3941

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/session.rs]

A server comparison MUST send every server the same client capabilities
in `initialize`, the same trace setting and the same network state, with
each server's telemetry and automatic updates turned off.

A server decides which features it registers, and how much it logs, from
what the client declares, so two servers given different capabilities
are two different workloads.

## REQ-3942

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A server-comparison record MUST name each compared server, its version,
the settings it ran with and its persisted-state condition, beside the
revision, build profile, machine, worker count, JDK and heap of the run.

A figure for "JDT LS" with no version can't be set beside next month's
figure, because the server changed in between and the record can't say
how much.

## REQ-3943

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-harness-tests/tests/judge_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/outcome_api.rs]

A server-comparison sample MUST count as a time only when its answer
passes a check against an expected answer derived once from the
project's sources, and as a failure otherwise.

An empty completion list arrives faster than a correct one, so a
comparison that times answers without checking them ranks the server
that gave up first.

## REQ-3944

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/session.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/lsp_client_api.rs]

When a request times out, the server crashes or the server answers with
an error, the server comparison MUST record the outcome as counted in
its scenario's total, keep the server's error output, and continue with
the next scenario.

A run that stops at the first timeout leaves no record, and one that
drops failed samples reports the latency of the requests a server could
answer as if it answered them all.

## REQ-3945

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/answers/requests.rs,
  tests/crates/vlie-bench-harness-tests/tests/outcome_api.rs]

A server comparison MUST report a scenario whose request the server
doesn't advertise as not offered, apart from both its timed samples and
its failures.

java-language-server offers no semantic tokens; counting that as a
failure blames it for a choice, and leaving the row blank hides a
feature the user doesn't get.

## REQ-3946

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/stress/concurrency.rs,
  tests/crates/vlie-bench-harness-tests/tests/outcome_api.rs]

When a server answers a request with a result computed for an older
version of the document, the server comparison MUST count the sample as
failed.

A server that answers from the text before the last keystroke saves the
reparse and shows the user stale completions or diagnostics, which is
not a faster answer to the question asked.

## REQ-3947

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/driver/milestones.rs]

When a server can't import a project's build, the server comparison MUST
still run every scenario on that project, count each failed check, and
name the project as not imported in the record.

java-language-server reads no Gradle build, and dropping
spring-framework and elasticsearch from its results would turn a missing
capability into a missing measurement.

## REQ-3948

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/record.rs,
  tests/crates/vlie-bench-harness-tests/tests/stats_api.rs]

A server comparison MUST report each request's latency as p50, p95, p99
and maximum over the samples of every run pooled together, each with its
sample count.

A minimum of per-run p95s keeps the quietest run's tail and hides the
slow one a user meets.

## REQ-3949

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-interactive-tests/tests/session_api/report.rs,
  tests/crates/vlie-bench-interactive-tests/tests/public_api/figures.rs,
  tests/crates/vlie-bench-harness-tests/tests/stats_api.rs]

A server comparison MUST report a p95 from fewer than 20 samples, or a
p99 from fewer than 100, as the maximum and label it so.

With five samples the 95th percentile is the slowest sample, and calling
it p95 claims a tail estimate the data can't give.

## REQ-3950

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/record.rs,
  tests/crates/vlie-bench-harness-tests/tests/stats_api.rs]

A server comparison MUST report each once-per-run figure, such as a
startup milestone or a session's CPU time, as the minimum of the runs
with their spread.

Load and throttling only add time to a whole-run figure, so its minimum
is the best estimate of the cost, while a per-request tail is a
distribution and is pooled instead.

## REQ-3951

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/facts/positions.rs,
  tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/facts_parse_api.rs]

A server comparison MUST choose every request position from the
project's source bytes by a recorded rule per position category, so the
same revision of a project yields the same positions on every machine
and for every server.

Positions picked at random, or from one server's answers, give each
server a different workload, and a later run can't reproduce an earlier
one.

## REQ-3952

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/answers/formatting.rs,
  tests/crates/vlie-bench-harness-tests/tests/outcome_api.rs]

A server comparison MUST report a whole-document request sent again with
no edit to the document since its last send as a cached answer, never as
computation.

Five identical folding requests at offset 0 measure one computation and
four cache reads, and a server that caches answers wins a contest the
user never runs.

## REQ-3953

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/facts/positions.rs,
  tests/crates/vlie-bench-harness-tests/tests/units/servers.rs,
  tests/crates/vlie-bench-servers-tests/tests/driver/milestones.rs]

A server comparison MUST measure the startup milestones, cold and warm,
with each of four kinds of first opened file: the project's largest
source file up to 5,000 lines, its smallest non-empty class, a test
file, and the file deepest in its module tree.

A server that imports modules on demand answers a file in the root
module quickly and one deep in the tree slowly, so one file kind
measures one case of the startup a user meets.

## REQ-3954

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/stress/edits.rs]

A server comparison MUST send every edit through
`textDocument/didChange`, once in each text-document sync kind the
server advertises.

An edit applied inside Vlie's process skips the protocol conversion and
scheduling that every other server pays, and a full-text sync sends the
whole file on each keystroke where an incremental one sends a range.

## REQ-3955

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/stress/edit_operations.rs,
  tests/crates/vlie-bench-servers-tests/tests/stress/edit_scenarios.rs]

A server comparison MUST type into a method body at 10 ms, 50 ms and 150
ms between keystrokes, and report the server's CPU time per keystroke
beside the latency of the answer that follows each one.

A server that answers each keystroke quickly by burning several cores
drains a laptop's battery and slows the build beside it, which wall time
alone never shows; 150 ms is typing at about 80 words a minute and 10 ms
an automated edit.

## REQ-3956

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/stress/edit_operations.rs,
  tests/crates/vlie-bench-servers-tests/tests/stress/edit_scenarios.rs]

A server comparison MUST time, from an edit, the arrival of correct
diagnostics for the edited file and for every file that depends on the
edited declaration, in each diagnostic mode, pull or push, the server
offers.

A signature change breaks callers in other files, and a server that
reports only the edited file looks fast because it hasn't done the work
the user needs.

## REQ-3957

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/stress/edit_operations.rs,
  tests/crates/vlie-bench-servers-tests/tests/stress/edit_scenarios.rs]

A server comparison MUST report, for each edit, the time to the server's
first diagnostics message apart from the time to diagnostics that pass
their check, beside the server's stated diagnostic delay.

JDT LS waits at least 400 ms before it validates an edit, so its time to
diagnostics is a scheduling choice as much as an analysis cost, and the
two can't be told apart unless both are on the page.

## REQ-3958

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/units/completion.rs,
  tests/crates/vlie-bench-servers-tests/tests/answers/completion.rs]

A server comparison MUST measure completion at an empty prefix and at
each of one, two, and three typed characters, re-querying whenever the
server marks its completion list incomplete, across the full set of
completion contexts: member access after `.`, static members after
`Type.`, unqualified names (locals, fields, and parameters), unimported
types, constructors after `new`, statement starts, annotations after
`@`, Javadoc tags after `@` in doc comments, lambdas with inferred
parameters, generic method chains, method references after `::`,
override stubs in a class body, large empty-prefix scopes, broken
statements missing a semicolon, and no-completion contexts (inside
string literals and comments) whose required answer is an empty list.

Users type a prefix and wait for each narrowed list, so measuring
completion only at an empty prefix misses the requests editors send most
frequently, and returning items inside a string literal or comment is
incorrect regardless of latency.

## REQ-3959

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/units/completion.rs,
  tests/crates/vlie-bench-servers-tests/tests/answers/completion.rs]

A server comparison MUST time `completionItem/resolve` on a selected
item, including the import edit for a type that isn't imported yet.

A server can return a list quickly by deferring documentation and import
edits to resolve, and the user waits for resolve when they accept the
item.

## REQ-3960

- class: functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A server comparison MUST include at least one scenario for every LSP
3.18 request that an editor sends while editing Java and that at least
one compared server advertises, covering completion and completion item
resolve, pull and push diagnostics, hover, signature help, navigation
(definition, declaration, type definition, implementation, references,
document highlight, call hierarchy, and type hierarchy), document and
workspace symbols, rename and prepare rename, code actions and resolve,
formatting (document, range, and on-type), folding ranges, selection
ranges, linked editing ranges, document links, semantic tokens (full,
delta, and range), inlay hints and resolve, code lens and resolve,
inline values, and file-system event requests.

A comparison limited to completion and diagnostics omits navigation,
structural, and refactoring requests where returning an incorrect answer
is easiest to disguise as low latency.

## REQ-3961

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/stress/concurrency.rs]

A server comparison MUST time, for a long-running request it cancels
with `$/cancelRequest`, the interval from the cancellation to the
server's response.

The protocol requires a response to a cancelled request, and a server
that finishes the cancelled work first keeps the user's next request
waiting behind it.

## REQ-3962

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/stress/concurrency.rs]

A server comparison MUST send syntax and completion requests before the
server reaches its indexed milestone, and time and check their answers
like any other sample.

A user starts typing before the index is ready, and a server that blocks
every request on its import is unusable for those first seconds or
minutes.

## REQ-3963

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/stress/concurrency.rs]

A server comparison MUST include scenarios that keep several requests in
flight at once, including edits sent while a request is pending, and
report per-request latency and the answers that came back stale or out
of order.

An editor sends completion, highlight, hover and semantic tokens
together on every keystroke, and a harness that sends one request at a
time measures a server no editor talks to.

## REQ-3964

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/stress/soak.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api/gate.rs,
  .github/workflows/lsp-budgets.yml]

A server comparison MUST run a session of at least 5,000 edits and
report how latency and resident memory change from the first window of
edits to the last.

A server that leaks a little memory on every edit passes every short
scenario and slows down over a working day; 5,000 edits at 150 ms is
about twelve minutes of typing, a default chosen for this requirement.

## REQ-3965

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/catalog.rs]

A server comparison MUST measure document symbols, completion and
diagnostics on files that contain a syntax error, such as a missing
closing brace or a statement without its semicolon.

Code being typed is broken most of the time, and a server whose answers
collapse after the first error looks fast on the clean files a benchmark
usually picks.

## REQ-3966

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/stress/files.rs]

A server comparison MUST time how long each server takes to answer
correctly after files change on disk outside the editor: one file
created, one file deleted, a client-side file rename, and a change of at
least 200 files at once.

A branch switch changes hundreds of files under a running server, and
the time until its answers match the new branch is a cost a user pays
several times a day.

## REQ-3967

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/sampler_api.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api/gate.rs,
  tests/crates/vlie-bench-servers-tests/tests/driver/session.rs,
  .github/workflows/lsp-budgets.yml]

A server comparison MUST sample the resident memory of each server's
whole process tree throughout the session, and report its peak and its
value at each startup milestone.

A server that runs Maven or Gradle in child processes during import
holds memory the server process alone doesn't show, and a peak read once
at exit misses the import entirely.

## REQ-3968

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-servers-tests/tests/driver/session.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/sampler_api.rs]

A server comparison MUST report each server's resident memory once it
settles after every open document is closed.

What a server keeps after the user closes their files is what it costs
the rest of the machine for the rest of the day.

## REQ-3969

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/sampler_api.rs]

A server comparison MUST report the user and system CPU time of each
server's process tree for each scenario group.

Two servers with the same latency can differ several times over in the
cores they keep busy, and CPU time is the part of the cost that wall
time hides.

## REQ-3970

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

A server comparison MUST take, for each compared server, how it is
installed and launched, its environment and settings, the persisted
state a cold run deletes, its readiness signals, its transport and its
diagnostic delay from one description of that server.

The three reference servers differ in each of these, from the status
that means ready to the directory that makes a run warm, so a fact about
one server written into the shared code makes the code wrong for the
other two.

## REQ-3971

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-harness-tests/tests/units/install.rs,
  tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs]

When a server comparison runs and a compared server isn't installed at
the version its description pins, the comparison MUST install that
version with no manual step and launch the server from it.

The owner asked on 2026-11-28 that the harness install and launch the
reference servers by default. Three hand-made installs at unknown
versions give a figure nobody can reproduce.

## REQ-3972

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

A server comparison MUST verify every server or JDK it installs against
a checksum its description records, and refuse to run a server whose
installation fails the check.

A download is input from outside the repository, and an unverified one
can be a different build than the version the record names, or not the
server at all.

## REQ-3973

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs]

A server comparison MUST count the time it spends installing a server or
a JDK toward no reported figure.

Installation happens once per machine and version, and a first run that
includes a download would make the first server measured look slowest.

## REQ-3974

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/units/install.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

A server comparison MUST run JVM-hosted servers on a JDK of the version
it pins, installed by the comparison itself, and never on the JDK the
machine's `JAVA_HOME` or `PATH` provides.

JDT LS needs Java 25 or newer, and a machine whose default is Java 21
either fails to start it or, for another server, measures a different
runtime than the next machine does.

## REQ-3975

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

Every server a comparison runs against MUST be open source.

The owner allowed on 2026-11-28 that the repository names open-source
tools, and a server the repository can't name can't have a description
in it.

## REQ-3977

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/lsp_process_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/lsp_client_api.rs]

When a compared server speaks the protocol over a socket rather than
standard input and output, a server comparison MUST time it at the
socket's bytes by the same rule it times standard streams.

nbcode's editor client connects through a connection argument and
ignores the process's standard input, so a harness that only reads
standard streams either can't measure it or measures it at a different
point.

## REQ-3978

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/record.rs]

A server comparison MUST report each scenario's first round after server
start as a figure of its own, beside the warm figure.

The first round is what a user meets on opening the editor, and a later
round is what they meet after a minute; folding the two into one number
describes neither.

## REQ-3979

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/catalog.rs]

A server comparison MUST by default measure five corpus projects whose
modules hold only Java sources, built by Maven or Gradle with no native
module: jackson-databind, rxjava, spoon, guava and checkstyle.

The owner directed on 2026-11-28 that the set keep only pure-Java
projects. A project with C++ modules or Kotlin sources, as elasticsearch
and spring-framework have, makes each server import and index code the
Java comparison never asks about, and a server that skips it looks
faster for it. Checkstyle's Groovy files are continuous-integration
scripts and its one C++ file is a documentation example; guava's Kotlin
scripts belong to a Gradle test fixture its Maven build doesn't include;
neither reaches a module's sources.

## REQ-3981

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/driver.rs]

A server comparison MUST report each cold milestone as the time from a
project with no model, which for a server that reads a model prepared
before the run includes that preparation, and for a server that imports
the build in its startup includes its import.

A milestone alone compares a file read with a build.

## REQ-3982

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/driver.rs]

The preparation a server comparison runs before any session MUST build a
Maven project's main and test classes, as it does for a Gradle project.

Every server then starts from a built project, and a server that reads
the build's outputs finds the same state whichever build tool the
project uses.

## REQ-3983

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/driver.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/lifecycle.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/lifecycle_tests.rs]

A server comparison MUST report the part of a model server's preparation
spent in a build phase apart from the rest of that preparation.

The build phase is work the other servers don't repeat, since the
comparison's own preparation has already run it.

## REQ-3985

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [SPC-0831]
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/session.rs]

A server comparison MUST append to a progress file beside the run's
logs, as it happens, a line for each session's start and end and for
each sample it records, naming the server, the project, the session and,
for a sample, the scenario, the outcome and the value.

The owner watches a run that takes hours on a live dashboard, and the
record the comparison writes at the end shows nothing before then, nor
anything of a run that was stopped.

## REQ-3986

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [SPC-0831]
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-bench-harness-tests/tests/servers_api.rs]

A server comparison MUST keep every server's persisted state inside the
run's state directory or the project's clone, and refuse a description
that names state anywhere else.

A cache in the user's home is shared with every other process on the
machine: a cold run that deletes Vlie's `~/.cache/vlie/stubs` deletes it
under another session's `vlie check`, and that session's decoding warms
the cache during what the record calls a cold run.

## REQ-3988

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/command_turns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_usage_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/usages_contention.rs]

When an edit cancels background collection of the workspace's symbol
usages, the server MUST resume and complete usage collection once edits
pause, without waiting for a `didSave` notification.

Without automatic resumption after edits settle, a client that edits
without saving forces references and call hierarchy requests to infer
every candidate file on demand instead of reading the precomputed usage
index.

## REQ-3990

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/session.rs]

A server comparison MUST read each LSP provider's capability options
from either the `initialize` response or a subsequent
`client/registerCapability` request, whichever supplies them.

When the benchmark client advertises `dynamicRegistration`, a server may
register providers such as completion (with `resolveProvider` and
trigger characters), workspace diagnostics, or on-type formatting after
indexing; reading capabilities only from `initialize` misclassifies
those dynamically registered features as not offered.

## REQ-3992

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests: [tests/crates/vlie-bench-harness-tests/tests/judge_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-servers-tests/tests/answers/completion.rs,
  tests/crates/vlie-bench-harness-tests/tests/units/completion.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/facts_checks_api.rs]

A server comparison MUST accept an `isIncomplete` completion list that
omits the expected label only in a multi-step scenario that re-queries
completion as the user types additional prefix characters.

Accepting any incomplete list on a single-request scenario allows a
server that never offers the expected name to record a false pass.

## REQ-3994

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06 to fix every failed
  comparison scenario
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/public_api/facts_edits_api.rs,
  tests/crates/vlie-bench-servers-tests/tests/stress/edit_operations.rs,
  tests/crates/vlie-bench-servers-tests/tests/stress/edit_scenarios.rs,
  tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs]

A server comparison MUST expect a diagnostic error after a method
signature edit only on call lines where `javac` reports an error for
that edit.

When a call site still resolves—such as to an inherited supertype method
or another applicable overload—`javac` reports no error on the call
line, so waiting for a call-site error causes a conforming server to
time out and record a false failure.

## REQ-3996

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [tests/crates/vlie-bench-servers-tests/tests/stress/files.rs]

A server comparison MUST measure external file discovery without a
`workspace/didChangeWatchedFiles` notification only in a session whose
client declares no `didChangeWatchedFiles.dynamicRegistration`
capability.

When a client advertises dynamic watched-file registration and accepts a
server's watcher registration, the client is responsible for delivering
file-system events, so a server that relies on client notifications
rather than its own disk watcher behaves correctly by waiting for them.

## REQ-3998

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs,
  tests/crates/vlie-bench-servers-tests/tests/answers/refactoring.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/facts_rename_api.rs]

A server comparison MUST require rename edits to match complete Java
rename semantics: renaming a method updates the entire override
hierarchy, renaming a type updates its imports and constructor names,
and rename requests on non-renameable targets (such as library symbols
or methods overriding a library method) are refused.

A rename that leaves an override, import, or constructor unrenamed
breaks the program, so the comparison must not reward incomplete edits
or penalize a server for refusing non-renameable symbols.

## REQ-4002

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/answers/refactoring.rs]

A server comparison MUST pass an unresolved-import `quickfix` code
action scenario when any of the server's returned code-action candidates
inserts the expected import declaration.

Multiple types may share the same simple name and be returned in any
order for the user to choose among, so checking only the first candidate
falsely rejects valid `quickfix` code action lists.

## REQ-4004

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/answers/requests.rs]

A server comparison MUST record a scenario as not offered when the
server's advertised capabilities do not include the specific sub-kind of
answer the scenario requests, such as a `refactor.extract` code-action
kind.

A server that advertises general `textDocument/codeAction` support
without advertising `refactor.extract` would otherwise be scored as
failing an extraction refactoring it never claimed to support.

## REQ-4006

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/answers/formatting.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/facts_documents_api.rs]

A server comparison MUST judge on-type formatting after a newline by the
indentation applied to the newly inserted line alone, and inline values
using a single-line `stoppedLocation` expecting only the variables
referenced up to that stop line.

Checking edits on the preceding line penalizes servers that leave prior
lines untouched during newline formatting, and passing a multi-line stop
range or expecting bindings declared or referenced after the stop tests
values outside the active debug stop.

## REQ-4008

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/answers/completion.rs,
  tests/crates/vlie-bench-harness-tests/tests/units/completion.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/facts_positions_api.rs]

A server comparison MUST fail a completion scenario check only for
defects in the specific capability that scenario measures.

For example, a `completionItem/resolve` check that fails because list
ranking truncated an expected label before resolve runs, or an
override-stub check that selects a fixed inherited method such as
`Object.clone` regardless of context, confounds the target metric with
ranking behavior.

## REQ-4010

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests:
  [tests/crates/vlie-bench-harness-tests/tests/public_api/facts_positions_api.rs,
  tests/crates/vlie-bench-harness-tests/tests/private_contracts_api.rs]

A server comparison MUST request linked editing ranges
(`textDocument/linkedEditingRange`) at Java statement labels and the
`break` and `continue` statements that reference them.

Linked editing for Java targets labeled statements and their
corresponding `break`/`continue` references rather than arbitrary local
variable occurrences, so querying at local variables tests positions
where no linked ranges are required.

## REQ-4012

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass
- tests: [tests/crates/vlie-bench-servers-tests/tests/driver/record.rs]

A server comparison MUST record an explicit outcome for every sample
site a scenario selects, including a `no site` outcome whenever no
qualifying position can be found at that site.

Omitting an outcome when a site yields no query position silently
shrinks the scenario's sample denominator and misrepresents coverage.

## REQ-7060

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A `vlie check` performance figure MUST be reported as the minimum of
repeated runs, never as their mean., high)

## REQ-7061

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-bench-tests/tests/bench_api/probe.rs]

A cold benchmark measurement MUST clear the stub cache under
`~/.cache/vlie/stubs` before every run, not once per project. A failure
to clear the cache MUST abort the measurement; a missing directory
counts as clear.

## REQ-7062

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A reported performance change on a project MUST NOT be smaller than that
project's own run-to-run spread.

## REQ-7374

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every performance change MUST land with a recorded measurement of its
effect.

## REQ-7411

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A performance or diagnostic change MUST NOT be validated on a single
corpus project alone.

## REQ-7413

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-bench-harness-tests/tests/units/compare.rs,
  tests/crates/vlie-bench-harness-tests/tests/public_api/comparison_api.rs]

When a local benchmark run shows a regression, the developer measuring
it SHOULD capture a flamegraph of the regressed run and attach it to the
pull request.

## REQ-7415

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The count of `parameterized_supertypes` calls per generic call site MUST
NOT grow with the arity of the generic types involved.

## REQ-7416

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The count of `parameterized_supertypes` calls per subtype check SHOULD
approach 1 or fall below it.

## REQ-7417

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A recorded pmd timing MUST state whether generated sources were included
in the analyzed workload., high)

## REQ-7418

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_cost_priority.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_longest_plan.rs,
  tests/crates/vlied-tests/tests/it/wave_order_contract.rs]

Per-unit cost recorded for scheduling MUST be measured after the shared
dependencies (module graph, workspace type index, classpath module
names) are warmed.

## REQ-7928

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A performance fix SHOULD record its predicted speedup before it lands,
so the measured result can confirm or refute the model.

## REQ-7929

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

A performance investigation asking which mechanism costs the time SHOULD
be answered with an operation counter rather than a wall-clock timer.

## REQ-4014

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/invalidation.rs,
  tests/crates/vlie-lsp-tests/tests/it/idle_public.rs,
  tests/crates/vlie-bench-servers-tests/tests/stress/soak.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api/gate.rs,
  tests/crates/vlie-bench-harness-tests/tests/units/processes.rs,
  .github/workflows/lsp-budgets.yml]

Over an editing session of 5,000 edits to open documents, the language
server's resident memory in the last 500-edit window MUST stay within
10% of its resident memory in the first 500-edit window.

## REQ-4016

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-bench-servers-tests/tests/stress/concurrency.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_membership.rs]

When every document is closed and the language server has received no
request for 5 seconds, the server MUST release the analysis it held for
those documents so that its resident memory falls to within 10% of what
it held once indexing finished.

## REQ-1418

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-bench-tests/tests/bench_api/api_change.rs]

A benchmark MUST make the same Java API change with one verified
transaction and with text edits in three pinned projects that mix Java
and Kotlin, compile each result with the project's own javac and
kotlinc, and record the compiler errors, tool calls, bytes exchanged,
files changed and time of both.

## REQ-2043

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: evaluation
- tests: [.github/workflows/first-use.yml,
  .github/workflows/release-verify.yml,
  tests/crates/vlie-xtask-core-tests/tests/it/report_api/sections.rs,
  tests/crates/vlie-xtask-release-tests/tests/release_contracts/first_use.rs,
  tests/crates/vlie-xtask-tests/tests/it/release_first_use.rs]

The first-use benchmark MUST measure installation, trust, project sync,
first syntax diagnostics and first correct semantic diagnostics from an
empty Vlie installation and project model for small Maven, Gradle and
mixed Android projects. It MUST report runs with cached build-tool
dependencies separately from cold downloads. With dependencies cached,
the correct semantic diagnostic SHOULD arrive within 60 seconds on the
reference machine. Nightly and release verification MUST install the
candidate and check that syntax diagnostics arrive before sync ends and
that the exact correct semantic diagnostic arrives after sync.
Installation, trust, sync, missing or incorrect diagnostics, and
out-of-order events fail acceptance. The automated checks record event
order and manual benchmarks record elapsed time.
