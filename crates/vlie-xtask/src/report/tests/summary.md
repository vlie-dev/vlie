# CI report

**Passed**: failures: 0, warnings: 0, commit ce47cc7b5412,
[run 42](https://github.com/o/r/actions/runs/42), event schedule,
2026-12-31T01:00:00Z.

## Jobs

| Job      | Result  |
| -------- | ------- |
| binaries | success |
| guide    | skipped |

## Performance

There is no previous snapshot to compare with.

Every figure is within its budget and its noise.

<details><summary>All 7 figures</summary>

| Input            | Figure                   | Value     | Limit          | Headroom | Spread | Change | Status |
| ---------------- | ------------------------ | --------- | -------------- | -------- | ------ | ------ | ------ |
| maven (cached)   | first correct diagnostic | 10.00 s   | 60.00 s        | 83.3 %   | 0.0 %  | –      | pass   |
| gradle (cached)  | first correct diagnostic | 10.00 s   | 60.00 s        | 83.3 %   | 0.0 %  | –      | pass   |
| android (cached) | first correct diagnostic | 10.00 s   | 60.00 s        | 83.3 %   | 0.0 %  | –      | pass   |
| p                | total                    | 2.00 s    | –              | –        | 25.0 % | –      | pass   |
| p                | p95 hover                | 10.00 ms  | &lt; 50.00 ms  | 80.0 %   | 0.0 %  | –      | pass   |
| p                | interrupted requests     | 0         | 0              | –        | 0.0 %  | –      | pass   |
| p                | batch peak RSS           | 2000.0 MB | &lt; 4000.0 MB | 50.0 %   | 0.0 %  | –      | pass   |

</details>

## Corpus

| Language | Projects | Lines | Check time | Highest peak RSS | Errors | Added | Fixed | Crashed | Not synced |
| -------- | -------- | ----- | ---------- | ---------------- | ------ | ----- | ----- | ------- | ---------- |
| java     | 2        | 2000  | 3 s        | 200.0 MB         | 0      | 0     | 4     | 0       | b          |

## Compiler oracle

| Shard         | Compilers     | Counts                                                                                                              |
| ------------- | ------------- | ------------------------------------------------------------------------------------------------------------------- |
| javac-1-of-1  | javac 27      | examples 3, level false negative 1, level false positive 0, match 3, missed 1, warning only lines with vlie error 0 |
| kotlin-1-of-1 | kotlinc 2.4.0 | acceptance agree 7, acceptance false positive 1, failed runs 1                                                      |

## Build

| Version | Build                        | Commit       |
| ------- | ---------------------------- | ------------ |
| 0.0.6   | 0.0.6+20261231.gce47cc7b5412 | ce47cc7b5412 |

## Signatures

| Platform        | Status               | Check of the final archive |
| --------------- | -------------------- | -------------------------- |
| darwin-arm64    | signed and notarized | accepted                   |
| linux-x64-glibc | unsigned             |                            |

## First use

| Project | Caches | Installed | First syntax error | Synced | First correct diagnostic |
| ------- | ------ | --------- | ------------------ | ------ | ------------------------ |
| maven   | cold   | 0.5 s     | 1.0 s              | 9.0 s  | 10.0 s                   |
| maven   | cached | 0.5 s     | 1.0 s              | 9.0 s  | 10.0 s                   |
| gradle  | cold   | 0.5 s     | 1.0 s              | 9.0 s  | 10.0 s                   |
| gradle  | cached | 0.5 s     | 1.0 s              | 9.0 s  | 10.0 s                   |
| android | cold   | 0.5 s     | 1.0 s              | 9.0 s  | 10.0 s                   |
| android | cached | 0.5 s     | 1.0 s              | 9.0 s  | 10.0 s                   |

## Profile-guided build

| Platform        | Runs | Plain   | Optimized | Ratio |
| --------------- | ---- | ------- | --------- | ----- |
| linux-x64-glibc | 5    | 2000 ms | 1500 ms   | 0.750 |

## Benchmark conditions

| Record       | Gated | Revision     | Profile | Machine               | Runner class | CPU  | Jobs | Stub cache | Load             |
| ------------ | ----- | ------------ | ------- | --------------------- | ------------ | ---- | ---- | ---------- | ---------------- |
| a-lsp-gate   | yes   | ce47cc7b5412 | release | linux x86_64, 4 cores | hosted       | EPYC | auto | warm       | 0.50, 1.25, 2.00 |
| a-references | yes   | ce47cc7b5412 | release | linux x86_64, 4 cores | hosted       | EPYC | auto | warm       | 0.50, 1.25, 2.00 |
| a-check      | no    | ce47cc7b5412 | release | linux x86_64, 4 cores | hosted       | EPYC | auto | warm       | 0.50, 1.25, 2.00 |
| a-memory     | yes   | ce47cc7b5412 | release | linux x86_64, 4 cores | hosted       | EPYC | auto | warm       | 0.50, 1.25, 2.00 |

## Binaries

| Platform | Profile | Binary | Size   |
| -------- | ------- | ------ | ------ |
| Linux    | debug   | vlie   | 0.0 MB |
| Linux    | debug   | vlied  | 0.0 MB |

## Compiler cache

| Job   | Hits | Misses | Size      |
| ----- | ---- | ------ | --------- |
| debug | 9    | 3      | 1500.0 MB |

The repository has 31 caches with 9000.0 MB in total.
