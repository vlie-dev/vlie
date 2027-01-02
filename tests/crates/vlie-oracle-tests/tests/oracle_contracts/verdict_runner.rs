// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::BTreeMap;
    #[cfg(unix)]
    use std::fmt::Write as _;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use clap::Parser;
    use vlie_fixtures::Verdict;
    use vlie_fixtures::inferred_types::{
        KnownTypeDifference, SemanticShape, SemanticType, TYPE_SIDECAR_SUFFIX, TypeDifference,
        TypeNullability, TypePosition, TypeRole, TypeSnapshot, TypeSourceRange,
    };
    use vlie_oracle::oracle::workspace_root;
    use vlie_oracle::verdict::{
        CompilerInputs, VerdictArgs, capture_javac_types, capture_javac_types_at, find_java,
        helper_failure, java, java_version, parse_javac_types, run, shift_at,
    };

    #[derive(Parser)]
    struct VerdictCli {
        #[command(flatten)]
        args: VerdictArgs,
    }

    fn parse_verdict_args(args: &[&str]) -> Result<VerdictArgs, clap::Error> {
        VerdictCli::try_parse_from(std::iter::once("verdict").chain(args.iter().copied()))
            .map(|cli| cli.args)
    }

    fn pinned_javac_version() -> String {
        let root = workspace_root().unwrap();
        vlie_oracle::jdk::pinned_version(&root).unwrap()
    }

    #[test]
    fn verdict_args_parse_flags_and_reject_conflicts() {
        assert!(parse_verdict_args(&[]).is_err());
        assert!(parse_verdict_args(&["a.java"]).is_ok());
        assert!(parse_verdict_args(&["--dry-run", "--java", "/jdk/bin/java", "a.java"]).is_ok());
        assert!(parse_verdict_args(&["--completed", "done.txt", "a.java"]).is_ok());
        assert!(parse_verdict_args(&["--compact-types", "--dry-run", "a.java"]).is_ok());
        assert!(
            parse_verdict_args(&["--compact-types", "--type-notes", "notes.json", "a.java"])
                .is_ok()
        );
        assert!(parse_verdict_args(&["--type-notes", "notes.json", "a.java"]).is_err());
        assert!(
            parse_verdict_args(&["--compact-types", "--java", "/jdk/bin/java", "a.java"]).is_err()
        );
        assert!(
            parse_verdict_args(&["--compact-types", "--completed", "done.txt", "a.java"]).is_err()
        );
    }

    #[test]
    fn find_java_returns_explicit_path() {
        let explicit = Path::new("/custom/jdk/bin/java");
        assert_eq!(find_java(Some(explicit)).unwrap(), explicit);
    }

    #[test]
    fn find_java_without_java_home_or_path_reports_missing_java() {
        const CHILD_ENV: &str = "VLIE_TEST_FIND_JAVA_CHILD";
        if let Some(mode) = std::env::var_os(CHILD_ENV) {
            if mode == "java_home" {
                let expected = PathBuf::from(std::env::var_os("JAVA_HOME").unwrap())
                    .join("bin")
                    .join(format!("java{}", std::env::consts::EXE_SUFFIX));
                assert_eq!(find_java(None).unwrap(), expected);
                return;
            }
            let java = find_java(None).unwrap();
            assert_eq!(java, Path::new("java"));
            let err = format!("{:#}", java_version(&java).unwrap_err());
            assert!(err.contains("running java -version"), "{err}");
            assert!(err.contains("is a JDK installed?"), "{err}");

            let dir = tempfile::tempdir().unwrap();
            let fixture = dir.path().join("A.java");
            fs::write(&fixture, "class A {}\n").unwrap();
            let args = parse_verdict_args(&[fixture.to_str().unwrap()]).unwrap();
            let run_err = format!("{:#}", run(&args).unwrap_err());
            assert!(run_err.contains("running java -version"), "{run_err}");
            return;
        }

        let empty_bin = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "verdict_runner::cases::find_java_without_java_home_or_path_reports_missing_java",
                "--nocapture",
            ])
            .env(CHILD_ENV, "missing")
            .env_remove("JAVA_HOME")
            .env("PATH", empty_bin.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "missing-java child failed:\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );

        let stale_output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "verdict_runner::cases::find_java_without_java_home_or_path_reports_missing_java",
                "--nocapture",
            ])
            .env(CHILD_ENV, "stale_java_home")
            .env("JAVA_HOME", empty_bin.path())
            .env("PATH", empty_bin.path())
            .output()
            .unwrap();
        let stale_stdout = String::from_utf8_lossy(&stale_output.stdout);
        assert!(
            stale_output.status.success() && stale_stdout.contains("1 passed"),
            "stale-JAVA_HOME child failed:\nstdout:\n{stale_stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&stale_output.stderr)
        );

        let fake_home = tempfile::tempdir().unwrap();
        let bin = fake_home.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::write(
            bin.join(format!("java{}", std::env::consts::EXE_SUFFIX)),
            "",
        )
        .unwrap();
        let home_output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "verdict_runner::cases::find_java_without_java_home_or_path_reports_missing_java",
                "--nocapture",
            ])
            .env(CHILD_ENV, "java_home")
            .env("JAVA_HOME", fake_home.path())
            .env("PATH", empty_bin.path())
            .output()
            .unwrap();
        let home_stdout = String::from_utf8_lossy(&home_output.stdout);
        assert!(
            home_output.status.success() && home_stdout.contains("1 passed"),
            "JAVA_HOME child failed:\nstdout:\n{home_stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&home_output.stderr)
        );
    }

    #[cfg(unix)]
    fn sh_quote(text: &str) -> String {
        format!("'{}'", text.replace('\'', "'\\''"))
    }

    #[cfg(unix)]
    fn frame_reply_octal(status: u8, stdout: &[u8], stderr: &[u8]) -> String {
        let mut out = String::new();
        let _ = write!(out, "\\{status:03o}");
        for part in [stdout, stderr] {
            for byte in u32::try_from(part.len())
                .unwrap()
                .to_be_bytes()
                .iter()
                .chain(part)
            {
                let _ = write!(out, "\\{byte:03o}");
            }
        }
        out
    }

    #[cfg(unix)]
    #[test]
    fn java_version_parses_stderr_and_handles_failures() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good-java");
        vlie_test_support::write_executable(
            &good,
            "#!/bin/sh\n\
             echo 'Picked up JAVA_TOOL_OPTIONS: \"-Xmx512m\"' >&2\n\
             echo 'openjdk version \"25.0.5\" 2026-10-20' >&2\n",
        )
        .unwrap();
        assert_eq!(java_version(&good).unwrap(), "25.0.5");

        let bad_output = dir.path().join("bad-java");
        vlie_test_support::write_executable(&bad_output, "#!/bin/sh\necho 'no release here' >&2\n")
            .unwrap();
        let err = java_version(&bad_output).unwrap_err();
        assert!(format!("{err:#}").contains("no version"), "{err:#}");

        let missing = dir.path().join("missing-java");
        let err = java_version(&missing).unwrap_err();
        assert!(format!("{err:#}").contains("-version"), "{err:#}");
    }

    #[test]
    fn helper_failure_classifies_all_outcomes() {
        let missing_trailer = "A.java\t1\t1\tWARNING\tcompiler.warn.x\t-\t-\n";
        assert!(
            helper_failure(missing_trailer, "")
                .unwrap()
                .contains("ends before its last line")
        );

        let unparsed = "-\t0\t0\tNOTE\tvlie.verdict.parsed\t0\t-\n";
        assert!(
            helper_failure(unparsed, "")
                .unwrap()
                .contains("judged no file and reported no error")
        );
        assert!(
            helper_failure(unparsed, "\n  option rejected  \n")
                .unwrap()
                .contains("option rejected")
        );

        let parsed = "-\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n";
        assert_eq!(helper_failure(parsed, ""), None);
        assert_eq!(
            helper_failure(parsed, "ordinary stderr note without trace\n"),
            None
        );

        let trace =
            "java.lang.AssertionError: boom\n\tat com.sun.tools.javac.Main.compile(Main.java:1)\n";
        assert!(
            helper_failure(parsed, trace)
                .unwrap()
                .contains("java.lang.AssertionError: boom")
        );

        let rejected = "A.java\t1\t1\tERROR\tcompiler.err.x\t-\t-\n\
                        -\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n";
        assert_eq!(helper_failure(rejected, trace), None);

        let rejected_unparsed = "A.java\t1\t1\tERROR\tcompiler.err.x\t-\t-\n\
                                 -\t0\t0\tNOTE\tvlie.verdict.parsed\t0\t-\n";
        assert_eq!(helper_failure(rejected_unparsed, ""), None);
    }

    #[test]
    fn parse_javac_types_validates_trailer_rows_and_partial_notes() {
        assert!(parse_javac_types("").is_err());
        assert!(parse_javac_types("VLIE_TYPE\t{}\n").is_err());
        assert!(parse_javac_types("VLIE_TYPE\tnot-json\nVLIE_TYPES_COMPLETE\n").is_err());

        let valid = concat!(
            "noise line ignored\n",
            "VLIE_TYPE\t{\"path\":\"/tmp/A.java\",\"start\":0,\"end\":1,\"role\":\"expression\",\"type\":{\"kind\":\"primitive\",\"name\":\"int\",\"nullability\":\"not_null\"}}\n",
            "VLIE_TYPES_PARTIAL\tjavac skipped synthetic tree\n",
            "VLIE_TYPES_COMPLETE\n"
        );
        let parsed = parse_javac_types(valid).unwrap();
        assert_eq!(parsed.rows.len(), 1);
        assert_eq!(parsed.rows[0].path, "/tmp/A.java");
        assert_eq!(parsed.notes, ["javac skipped synthetic tree"]);
    }

    #[cfg(unix)]
    #[test]
    fn capture_javac_types_handles_empty_sources_cwd_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        let nonexistent = dir.path().join("no-java");
        let empty = capture_javac_types(&nonexistent, Path::new("H.java"), &[], &[]).unwrap();
        assert!(empty.is_empty());

        let failing = dir.path().join("fail-java");
        vlie_test_support::write_executable(&failing, "#!/bin/sh\necho 'boom' >&2\nexit 1\n")
            .unwrap();
        let err = capture_javac_types_at(
            &failing,
            Path::new("H.java"),
            &[],
            &[PathBuf::from("A.java")],
            None,
        )
        .err()
        .unwrap();
        assert!(format!("{err:#}").contains("boom"), "{err:#}");

        let bad_utf8 = dir.path().join("utf8-java");
        vlie_test_support::write_executable(&bad_utf8, "#!/bin/sh\nprintf '\\377\\376'\n").unwrap();
        let err = capture_javac_types_at(
            &bad_utf8,
            Path::new("H.java"),
            &[],
            &[PathBuf::from("A.java")],
            None,
        )
        .err()
        .unwrap();
        assert!(format!("{err:#}").contains("not UTF-8"), "{err:#}");

        let cwd_dir = dir.path().join("work");
        fs::create_dir(&cwd_dir).unwrap();
        let good = dir.path().join("good-java");
        vlie_test_support::write_executable(
            &good,
            "#!/bin/sh\n\
             printf 'VLIE_TYPES_PARTIAL\\tcwd=%s\\n' \"$PWD\"\n\
             printf 'VLIE_TYPES_COMPLETE\\n'\n",
        )
        .unwrap();
        let captured = capture_javac_types_at(
            &good,
            Path::new("H.java"),
            &["-proc:none".into()],
            &[PathBuf::from("A.java")],
            Some(&cwd_dir),
        )
        .unwrap();
        assert!(captured.rows.is_empty());
        assert_eq!(
            captured.notes,
            [format!("cwd={}", cwd_dir.canonicalize().unwrap().display())]
        );
    }

    #[cfg(unix)]
    #[test]
    fn persistent_java_worker_reuses_idle_process_and_drops_failed_workers() {
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("JavacVerdict.java");
        fs::write(&helper, "").unwrap();
        let starts = dir.path().join("starts.log");
        let worker_script = dir.path().join("fake-java");
        // Implements the binary length-prefixed protocol in verdict/java.rs.
        let starts_q = sh_quote(&starts.to_string_lossy());
        let fail_status = frame_reply_octal(0, b"", b"worker status failure\n");
        let bad_utf8 = frame_reply_octal(1, b"\xff\xfe", b"");
        let helper_fail = frame_reply_octal(1, b"truncated without trailer\n", b"");
        let types_ok = frame_reply_octal(1, b"VLIE_TYPES_COMPLETE\n", b"");
        let diag_ok = frame_reply_octal(1, b"-\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n", b"");
        let body = format!(
            r#"#!/bin/sh
LC_ALL=C
export LC_ALL

printf 'start\n' >> {starts_q}

read_u32() {{
  bytes=$(dd bs=1 count=4 2>/dev/null | od -An -tu1)
  set -- $bytes
  [ $# -eq 4 ] || return 1
  printf '%d' $(( (($1 * 256 + $2) * 256 + $3) * 256 + $4 ))
}}

while argc=$(read_u32); do
  mode="diag"
  i=0
  while [ "$i" -lt "$argc" ]; do
    len=$(read_u32) || exit 0
    if [ "$len" -gt 0 ]; then
      arg=$(dd bs=1 count="$len" 2>/dev/null)
    else
      arg=""
    fi
    case "$arg" in
      FAIL_STATUS) mode="fail_status" ;;
      EOF_EARLY) mode="eof_early" ;;
      BAD_UTF8) mode="bad_utf8" ;;
      HELPER_FAIL) mode="helper_fail" ;;
      --vlie-types-only)
        if [ "$mode" = "diag" ]; then
          mode="types"
        fi
        ;;
    esac
    i=$((i + 1))
  done
  case "$mode" in
    eof_early) exit 0 ;;
    fail_status) printf '{fail_status}' ;;
    bad_utf8) printf '{bad_utf8}' ;;
    helper_fail) printf '{helper_fail}' ;;
    types) printf '{types_ok}' ;;
    diag) printf '{diag_ok}' ;;
  esac
done
"#
        );
        vlie_test_support::write_executable(&worker_script, body).unwrap();

        let pool = java::Compilers::new(&worker_script, &helper, dir.path());
        let src = [PathBuf::from("A.java")];

        let (d1, t1) = pool.capture(&[], &src).unwrap();
        assert!(d1.contains("vlie.verdict.parsed\t1"));
        assert!(t1.contains("VLIE_TYPES_COMPLETE"));
        let (d2, t2) = pool.capture(&[], &src).unwrap();
        assert!(d2.contains("vlie.verdict.parsed\t1"));
        assert!(t2.contains("VLIE_TYPES_COMPLETE"));
        assert_eq!(fs::read_to_string(&starts).unwrap().lines().count(), 1);

        let err = pool.capture(&["FAIL_STATUS".into()], &src).unwrap_err();
        assert!(
            format!("{err:#}").contains("worker status failure"),
            "{err:#}"
        );

        let err = pool.capture(&["EOF_EARLY".into()], &src).unwrap_err();
        assert!(
            format!("{err:#}").contains("stopped before its reply"),
            "{err:#}"
        );

        let err = pool.capture(&["BAD_UTF8".into()], &src).unwrap_err();
        assert!(format!("{err:#}").contains("not UTF-8"), "{err:#}");

        let err = pool.capture(&["HELPER_FAIL".into()], &src).unwrap_err();
        assert!(
            format!("{err:#}").contains("ends before its last line"),
            "{err:#}"
        );

        // Previous failures dropped their workers, so a healthy request spawns a new one.
        pool.capture(&[], &src).unwrap();
        assert!(fs::read_to_string(&starts).unwrap().lines().count() >= 5);
    }

    #[cfg(unix)]
    #[test]
    fn persistent_java_worker_recycles_after_max_requests() {
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join("JavacVerdict.java");
        fs::write(&helper, "").unwrap();
        let starts = dir.path().join("starts.log");
        let worker_script = dir.path().join("recycle-java");
        let starts_q = sh_quote(&starts.to_string_lossy());
        let diag_ok = frame_reply_octal(1, b"-\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n", b"");
        let types_ok = frame_reply_octal(1, b"VLIE_TYPES_COMPLETE\n", b"");
        // Each `capture(&[], &[])` sends a 10-byte diagnostics frame (`["--"]`)
        // followed by a 31-byte types frame (`["--vlie-types-only", "--"]`).
        let body = format!(
            r#"#!/bin/sh
LC_ALL=C
export LC_ALL

printf 'start\n' >> {starts_q}

while [ "$(dd bs=1 count=10 2>/dev/null | wc -c)" -eq 10 ]; do
  printf '{diag_ok}'
  [ "$(dd bs=1 count=31 2>/dev/null | wc -c)" -eq 31 ] || break
  printf '{types_ok}'
done
"#
        );
        vlie_test_support::write_executable(&worker_script, body).unwrap();

        let pool = java::Compilers::new(&worker_script, &helper, dir.path());
        // `MAX_REQUESTS` is 128; each capture issues 2 requests, so 64 captures fill one worker.
        for _ in 0..64 {
            let (diag, types) = pool.capture(&[], &[]).unwrap();
            assert!(diag.contains("vlie.verdict.parsed\t1"));
            assert!(types.contains("VLIE_TYPES_COMPLETE"));
        }
        assert_eq!(fs::read_to_string(&starts).unwrap().lines().count(), 1);

        // The 64th capture retired the worker; the 65th spawns a fresh JVM, which the 66th reuses.
        pool.capture(&[], &[]).unwrap();
        assert_eq!(fs::read_to_string(&starts).unwrap().lines().count(), 2);
        pool.capture(&[], &[]).unwrap();
        assert_eq!(fs::read_to_string(&starts).unwrap().lines().count(), 2);
    }

    #[test]
    fn compiler_inputs_rejects_duplicates_and_invalid_values() {
        for lines in [
            &["//! source: 8", "//! source: 11"][..],
            &["//! language-version: bad"],
            &["//! language-version: 2.1", "//! language-version: 2.2"],
            &["//! api-version: nope"],
            &["//! api-version: 2.0", "//! api-version: 2.1"],
            &["//! kotlin-compiler: bad"],
            &["//! kotlin-compiler: 2.4.20", "//! kotlin-compiler: 2.4.21"],
            &["//! module-options:"],
            &["//! kotlin-module-name:"],
            &["//! kotlin-module-name: a", "//! kotlin-module-name: b"],
        ] {
            let header: Vec<String> = lines.iter().map(|l| format!("{l}\n")).collect();
            assert!(CompilerInputs::read(&header).is_err(), "{lines:?}");
        }

        let header: Vec<String> = [
            "//! xlint: unchecked\n",
            "//! xlint: deprecation, rawtypes\n",
            "//! processors: lombok\n",
            "//! processors: auto-value\n",
            "//! module-options: :a -Werror\n",
            "//! module-options: :b -nowarn\n",
            "//! unknown-key: ignored\n",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let parsed = CompilerInputs::read(&header).unwrap();
        assert_eq!(parsed.xlint, ["unchecked", "deprecation", "rawtypes"]);
        assert_eq!(parsed.processors, ["lombok", "auto-value"]);
        assert_eq!(
            parsed.module_options,
            [
                (":a".to_string(), vec!["-Werror".to_string()]),
                (":b".to_string(), vec!["-nowarn".to_string()]),
            ]
        );
    }

    #[test]
    fn shift_at_handles_negative_delta_saturation_and_malformed_tokens() {
        assert_eq!(
            shift_at("//! at: J00019@5:2, J01001@1:4\n", -2),
            "//! at: J00019@3:2 J01001@0:4\n"
        );
        assert_eq!(
            shift_at("//! at: J00019@3:5 malformed J01001@bad:1\n", 1),
            "//! at: J00019@4:5 malformed J01001@bad:1\n"
        );
    }

    #[cfg(unix)]
    struct FakeJdk {
        _dir: tempfile::TempDir,
        java: PathBuf,
        log: PathBuf,
    }

    #[cfg(unix)]
    fn make_fake_jdk(
        version: &str,
        javac_fail_match: &str,
        jar_fail_match: &str,
        diag_mode: &str,
    ) -> FakeJdk {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let log = dir.path().join("invocations.log");
        let java = bin.join("java");
        let javac = bin.join("javac");
        let jar = bin.join("jar");

        let log_q = sh_quote(&log.to_string_lossy());
        let version_q = sh_quote(version);
        let diag_mode_q = sh_quote(diag_mode);
        let javac_fail_q = sh_quote(javac_fail_match);
        let jar_fail_q = sh_quote(jar_fail_match);

        let java_body = format!(
            r#"#!/bin/sh
LC_ALL=C
export LC_ALL

log={log_q}
version={version_q}
diag_mode={diag_mode_q}
nl='
'
tab=$(printf '\t')

{{
  printf 'java'
  for a in "$@"; do
    printf '\t%s' "$a"
  done
  printf '\n'
}} >> "$log"

if [ $# -eq 1 ] && [ "$1" = "-version" ]; then
  printf 'openjdk version "%s" 2026-10-20\n' "$version" >&2
  exit 0
fi

read_u32() {{
  bytes=$(dd bs=1 count=4 2>/dev/null | od -An -tu1)
  set -- $bytes
  [ $# -eq 4 ] || return 1
  printf '%d' $(( (($1 * 256 + $2) * 256 + $3) * 256 + $4 ))
}}

write_u32() {{
  n=$1
  printf "$(printf '\\%03o\\%03o\\%03o\\%03o' \
    $(( (n / 16777216) % 256 )) \
    $(( (n / 65536) % 256 )) \
    $(( (n / 256) % 256 )) \
    $(( n % 256 )))"
}}

build_response() {{
  is_types=$1
  first_src=$2
  types_out=$3
  if [ "$is_types" -eq 1 ]; then
    resp="${{types_out}}VLIE_TYPES_COMPLETE${{nl}}"
  elif [ "$diag_mode" = "malformed" ]; then
    resp="bad${{tab}}line${{nl}}-${{tab}}0${{tab}}0${{tab}}NOTE${{tab}}vlie.verdict.parsed${{tab}}1${{tab}}-${{nl}}"
  elif [ "$diag_mode" = "error" ]; then
    resp="${{first_src}}${{tab}}1${{tab}}1${{tab}}ERROR${{tab}}compiler.err.cant.resolve${{tab}}-${{tab}}kindname.variable${{nl}}-${{tab}}0${{tab}}0${{tab}}NOTE${{tab}}vlie.verdict.parsed${{tab}}1${{tab}}-${{nl}}"
  else
    resp="-${{tab}}0${{tab}}0${{tab}}NOTE${{tab}}vlie.verdict.parsed${{tab}}1${{tab}}-${{nl}}"
  fi
}}

is_worker=0
for a in "$@"; do
  if [ "$a" = "--vlie-worker" ]; then
    is_worker=1
    break
  fi
done

if [ "$is_worker" -eq 1 ]; then
  while argc=$(read_u32); do
    is_types=0
    after_dash=0
    first_src="-"
    types_out=""
    req_log=""
    i=0
    while [ "$i" -lt "$argc" ]; do
      len=$(read_u32) || exit 0
      if [ "$len" -gt 0 ]; then
        arg=$(dd bs=1 count="$len" 2>/dev/null)
      else
        arg=""
      fi
      req_log="${{req_log}}${{tab}}${{arg}}"
      if [ "$after_dash" -eq 1 ]; then
        if [ "$first_src" = "-" ]; then
          first_src="$arg"
        fi
        case "$arg" in
          *.java)
            if [ -f "$arg" ]; then
              types_out="${{types_out}}VLIE_TYPE${{tab}}{{\"path\":\"${{arg}}\",\"start\":0,\"end\":5,\"role\":\"expression\",\"type\":{{\"kind\":\"primitive\",\"name\":\"int\",\"nullability\":\"not_null\"}}}}${{nl}}"
            fi
            ;;
        esac
      elif [ "$arg" = "--" ]; then
        after_dash=1
      elif [ "$arg" = "--vlie-types-only" ]; then
        is_types=1
      fi
      i=$((i + 1))
    done
    printf 'worker%s\n' "$req_log" >> "$log"
    build_response "$is_types" "$first_src" "$types_out"
    printf '\001'
    write_u32 "${{#resp}}"
    printf '%s' "$resp"
    printf '\000\000\000\000'
  done
else
  is_types=0
  after_dash=0
  first_src="-"
  types_out=""
  for arg in "$@"; do
    if [ "$after_dash" -eq 1 ]; then
      if [ "$first_src" = "-" ]; then
        first_src="$arg"
      fi
      case "$arg" in
        *.java)
          if [ -f "$arg" ]; then
            types_out="${{types_out}}VLIE_TYPE${{tab}}{{\"path\":\"${{arg}}\",\"start\":0,\"end\":5,\"role\":\"expression\",\"type\":{{\"kind\":\"primitive\",\"name\":\"int\",\"nullability\":\"not_null\"}}}}${{nl}}"
          fi
          ;;
      esac
    elif [ "$arg" = "--" ]; then
      after_dash=1
    elif [ "$arg" = "--vlie-types-only" ]; then
      is_types=1
    fi
  done
  build_response "$is_types" "$first_src" "$types_out"
  printf '%s' "$resp"
fi
"#
        );
        vlie_test_support::write_executable(&java, java_body).unwrap();

        let javac_body = format!(
            r#"#!/bin/sh
log={log_q}
fail={javac_fail_q}

{{
  printf 'javac'
  for a in "$@"; do
    printf '\t%s' "$a"
  done
  printf '\n'
}} >> "$log"

if [ -n "$fail" ]; then
  for a in "$@"; do
    case "$a" in
      *"$fail"*)
        printf 'forced javac failure\n' >&2
        exit 1
        ;;
    esac
  done
fi

while [ $# -gt 0 ]; do
  if [ "$1" = "-d" ]; then
    shift
    mkdir -p "$1"
    printf '\312\376\272\276' > "$1/Built.class"
    break
  fi
  shift
done
"#
        );
        vlie_test_support::write_executable(&javac, javac_body).unwrap();

        let jar_body = format!(
            r#"#!/bin/sh
log={log_q}
fail={jar_fail_q}

{{
  printf 'jar'
  for a in "$@"; do
    printf '\t%s' "$a"
  done
  printf '\n'
}} >> "$log"

if [ -n "$fail" ]; then
  for a in "$@"; do
    case "$a" in
      *"$fail"*)
        printf 'forced jar failure\n' >&2
        exit 1
        ;;
    esac
  done
fi

while [ $# -gt 0 ]; do
  if [ "$1" = "--file" ]; then
    shift
    mkdir -p "$(dirname "$1")"
    printf 'PK\005\006\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000' > "$1"
    break
  fi
  shift
done
"#
        );
        vlie_test_support::write_executable(&jar, jar_body).unwrap();

        FakeJdk {
            _dir: dir,
            java,
            log,
        }
    }

    #[cfg(unix)]
    #[test]
    fn verdict_run_rejects_unpinned_jdk_and_empty_directory() {
        let wrong_jdk = make_fake_jdk("99.0.1", "", "", "ok");
        let dir = tempfile::tempdir().unwrap();
        let fixture = dir.path().join("A.java");
        fs::write(&fixture, "class A {}\n").unwrap();
        let args = parse_verdict_args(&[
            "--java",
            wrong_jdk.java.to_str().unwrap(),
            fixture.to_str().unwrap(),
        ])
        .unwrap();
        let err = run(&args).unwrap_err();
        assert!(format!("{err:#}").contains("does not pin it"), "{err:#}");

        let pinned = pinned_javac_version();
        let good_jdk = make_fake_jdk(&pinned, "", "", "ok");
        let empty = tempfile::tempdir().unwrap();
        let args = parse_verdict_args(&[
            "--java",
            good_jdk.java.to_str().unwrap(),
            empty.path().to_str().unwrap(),
        ])
        .unwrap();
        let err = run(&args).unwrap_err();
        assert!(
            format!("{err:#}").contains("no .java, .kt or .kts fixtures"),
            "{err:#}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn verdict_run_records_shifts_preserves_known_diffs_and_honors_dry_run_and_completed() {
        let pinned = pinned_javac_version();
        let jdk = make_fake_jdk(&pinned, "", "", "error");
        let dir = tempfile::tempdir().unwrap();
        let fixture = dir.path().join("Sample.java");
        let initial = "//! at: J00019@3:1\nclass Sample {}\n// ===== after edit\nclass Later {}\n";
        fs::write(&fixture, initial).unwrap();
        let manifest = dir.path().join("completed.txt");

        // Pre-populate a sidecar with a known difference to verify preservation.
        let sidecar = dir.path().join(format!("Sample.java{TYPE_SIDECAR_SUFFIX}"));
        let mut prior = TypeSnapshot::new(BTreeMap::new(), "old".into(), vec![]);
        prior.known_differences.push(KnownTypeDifference {
            issue: 4068,
            reason: "tracked".into(),
            difference: TypeDifference {
                range: TypeSourceRange {
                    file: "Sample.java".into(),
                    start: TypePosition { line: 1, column: 1 },
                    end: TypePosition { line: 1, column: 2 },
                },
                role: TypeRole::Expression,
                compiler: vec![],
                vlie: vec![SemanticType::new(
                    SemanticShape::Primitive { name: "int".into() },
                    TypeNullability::NotNull,
                )],
            },
        });
        fs::write(&sidecar, prior.to_compact_json().unwrap()).unwrap();

        // Dry run writes nothing.
        let dry = parse_verdict_args(&[
            "--java",
            jdk.java.to_str().unwrap(),
            "--dry-run",
            "--completed",
            manifest.to_str().unwrap(),
            fixture.to_str().unwrap(),
        ])
        .unwrap();
        run(&dry).unwrap();
        assert_eq!(fs::read_to_string(&fixture).unwrap(), initial);
        assert!(!manifest.exists());

        // Real run writes verdict, shifts `//! at:`, preserves `after edit`, writes manifest & sidecar.
        let real = parse_verdict_args(&[
            "--java",
            jdk.java.to_str().unwrap(),
            "--completed",
            manifest.to_str().unwrap(),
            fixture.to_str().unwrap(),
        ])
        .unwrap();
        run(&real).unwrap();

        let updated = fs::read_to_string(&fixture).unwrap();
        assert!(updated.contains("//! at: J00019@4:1\n"), "{updated}");
        assert!(updated.contains("// ===== after edit\nclass Later {}\n"));
        let verdict_line = updated
            .lines()
            .find_map(|l| l.strip_prefix("//! verdict: "))
            .unwrap();
        let parsed = Verdict::parse(verdict_line).unwrap();
        assert_eq!(parsed.compiler, "javac");
        assert!(!parsed.accepts);
        assert_eq!(parsed.diagnostics.len(), 1);
        assert_eq!(parsed.diagnostics[0].key, "compiler.err.cant.resolve");
        assert_eq!(
            parsed.diagnostics[0].kind.as_deref(),
            Some("kindname.variable")
        );

        let snapshot = TypeSnapshot::from_compact_json(&fs::read(&sidecar).unwrap()).unwrap();
        assert_eq!(snapshot.known_differences.len(), 1);
        assert_eq!(snapshot.known_differences[0].issue, 4068);
        assert_eq!(snapshot.records.len(), 1);

        let completed_text = fs::read_to_string(&manifest).unwrap();
        assert!(completed_text.contains("Sample.java"), "{completed_text}");

        // Second run is unchanged.
        run(&real).unwrap();
        assert_eq!(fs::read_to_string(&fixture).unwrap(), updated);
    }

    #[cfg(unix)]
    #[test]
    fn verdict_run_builds_classpath_modulepath_patcharchive_and_handles_special_fixtures() {
        let pinned = pinned_javac_version();
        let jdk = make_fake_jdk(&pinned, "", "", "ok");
        let dir = tempfile::tempdir().unwrap();

        // 1. Fixture exercising modulepath, classpath (source + resource + manifest + hex class),
        //    patcharchive, sourcepath, classfiles, prebuilt jar, and project file.
        let archive_fixture = dir.path().join("Archives.java");
        let empty_zip_hex = "504b0506000000000000000000000000000000000000";
        fs::write(
            &archive_fixture,
            format!(
                "// ===== file: modulepath/modA/module-info.java =====\n\
                 module modA {{}}\n\
                 // ===== file: classpath/dep/p/Lib.java =====\n\
                 package p; public class Lib {{}}\n\
                 // ===== file: classpath/dep/META-INF/MANIFEST.MF =====\n\
                 Manifest-Version: 1.0\n\
                 // ===== file: classpath/dep/META-INF/services/Svc =====\n\
                 p.Lib\n\
                 // ===== file: classpath/dep/p/Raw.class =====\n\
                 cafebabe\n\
                 // ===== file: patcharchive/java.base/java/lang/Patch.java =====\n\
                 package java.lang; class Patch {{}}\n\
                 // ===== file: sourcepath/sp/OnDemand.java =====\n\
                 package sp; public class OnDemand {{}}\n\
                 // ===== file: classfiles/q/Loose.class =====\n\
                 cafebabe\n\
                 // ===== file: classpath/prebuilt.jar =====\n\
                 {empty_zip_hex}\n\
                 // ===== file: lombok.config =====\n\
                 config.stopBubbling = true\n\
                 // ===== file: Main.java =====\n\
                 class Main {{}}\n"
            ),
        )
        .unwrap();

        let args = parse_verdict_args(&[
            "--java",
            jdk.java.to_str().unwrap(),
            archive_fixture.to_str().unwrap(),
        ])
        .unwrap();
        run(&args).unwrap();

        let log = fs::read_to_string(&jdk.log).unwrap();
        assert!(
            log.lines().any(
                |line| line.starts_with("jar\t") && line.split('\t').any(|a| a == "--manifest")
            ),
            "{log}"
        );
        let own_compile = log
            .lines()
            .find(|line| {
                (line.starts_with("java\t") || line.starts_with("worker\t"))
                    && line.contains("Main.java")
                    && !line.contains("--vlie-types-only")
            })
            .unwrap_or_else(|| panic!("missing fixture compilation in log:\n{log}"));
        let tokens: Vec<&str> = own_compile.split('\t').collect();
        let arg_value = |flag: &str| -> &str {
            tokens
                .windows(2)
                .find_map(|pair| (pair[0] == flag).then_some(pair[1]))
                .unwrap_or_else(|| panic!("missing {flag} in fixture compile:\n{own_compile}"))
        };
        let classpath_entries: Vec<PathBuf> =
            std::env::split_paths(arg_value("-classpath")).collect();
        assert!(
            classpath_entries
                .iter()
                .any(|entry| entry.ends_with("classpath/dep.jar")),
            "expected dep.jar on fixture classpath: {classpath_entries:?}\n{own_compile}"
        );
        assert!(
            classpath_entries
                .iter()
                .any(|entry| entry.ends_with("prebuilt/prebuilt.jar")),
            "expected prebuilt.jar on fixture classpath: {classpath_entries:?}\n{own_compile}"
        );
        assert!(
            classpath_entries
                .iter()
                .any(|entry| entry.ends_with("classfiles")),
            "expected classfiles on fixture classpath: {classpath_entries:?}\n{own_compile}"
        );
        let patch_arg = arg_value("--patch-module");
        assert!(
            patch_arg.starts_with("java.base=")
                && patch_arg.ends_with("patcharchive/java.base.jar"),
            "expected java.base patch archive on fixture compile: {patch_arg}\n{own_compile}"
        );
        assert!(
            Path::new(arg_value("--module-path")).ends_with("modulepath"),
            "expected modulepath on fixture compile:\n{own_compile}"
        );
        assert!(
            Path::new(arg_value("-sourcepath")).ends_with("sourcepath"),
            "expected sourcepath on fixture compile:\n{own_compile}"
        );

        // 2. Types-layer fixture without verdict stays without verdict line.
        let types_dir = dir.path().join("tests/layers/types");
        fs::create_dir_all(&types_dir).unwrap();
        let types_fixture = types_dir.join("T.java");
        fs::write(&types_fixture, "class T {}\n").unwrap();
        let args = parse_verdict_args(&[
            "--java",
            jdk.java.to_str().unwrap(),
            types_fixture.to_str().unwrap(),
        ])
        .unwrap();
        run(&args).unwrap();
        assert!(
            !fs::read_to_string(&types_fixture)
                .unwrap()
                .contains("//! verdict:")
        );

        // 3. Mixed Java + Kotlin without kotlin-module-name is skipped.
        let mixed = dir.path().join("Mixed.java");
        let mixed_src =
            "// ===== file: A.java =====\nclass A {}\n// ===== file: B.kt =====\nclass B\n";
        fs::write(&mixed, mixed_src).unwrap();
        let args = parse_verdict_args(&[
            "--java",
            jdk.java.to_str().unwrap(),
            mixed.to_str().unwrap(),
        ])
        .unwrap();
        run(&args).unwrap();
        assert_eq!(fs::read_to_string(&mixed).unwrap(), mixed_src);

        // 4. Multi-build-module fixture with module-options and patched descriptor.
        let modular = dir.path().join("Modular.java");
        fs::write(
            &modular,
            "//! module-options: :app -nowarn\n\
             // ===== file: lib/module-info.java =====\n\
             // MODULE: :lib ->\n\
             module shared {}\n\
             // ===== file: lib/p/L.java =====\n\
             // MODULE: :lib ->\n\
             package p; public class L {}\n\
             // ===== file: app/module-info.java =====\n\
             // MODULE: :app -> :lib\n\
             module shared {}\n\
             // ===== file: app/p/A.java =====\n\
             // MODULE: :app -> :lib\n\
             package p; class A {}\n",
        )
        .unwrap();
        let args = parse_verdict_args(&[
            "--java",
            jdk.java.to_str().unwrap(),
            modular.to_str().unwrap(),
        ])
        .unwrap();
        run(&args).unwrap();
        assert!(
            fs::read_to_string(&modular)
                .unwrap()
                .contains("//! verdict:")
        );

        // 5. UTF-16LE fixture with BOM and header preserves encoding.
        let utf16 = dir.path().join("Utf16.java");
        let mut bytes = vec![0xFFu8, 0xFEu8];
        for unit in "//! options: -encoding UTF-16LE\nclass Utf16 {}\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&utf16, &bytes).unwrap();
        let args = parse_verdict_args(&[
            "--java",
            jdk.java.to_str().unwrap(),
            utf16.to_str().unwrap(),
        ])
        .unwrap();
        run(&args).unwrap();
        let updated = fs::read(&utf16).unwrap();
        assert_eq!(&updated[..2], &[0xFF, 0xFE]);
    }

    #[cfg(unix)]
    #[test]
    fn verdict_run_reports_archive_build_and_input_errors() {
        let pinned = pinned_javac_version();
        let dir = tempfile::tempdir().unwrap();

        // Classpath javac failure & jar failure.
        let cp_fix = dir.path().join("Cp.java");
        fs::write(
            &cp_fix,
            "// ===== file: classpath/dep/p/Lib.java =====\npackage p; class Lib {}\n\
             // ===== file: Main.java =====\nclass Main {}\n",
        )
        .unwrap();
        let fail_javac = make_fake_jdk(&pinned, "classpath-src", "", "ok");
        let args = parse_verdict_args(&[
            "--java",
            fail_javac.java.to_str().unwrap(),
            cp_fix.to_str().unwrap(),
        ])
        .unwrap();
        assert!(
            format!("{:#}", run(&args).unwrap_err())
                .contains("compiling class path JAR dep failed")
        );

        let fail_jar = make_fake_jdk(&pinned, "", "classpath", "ok");
        let args = parse_verdict_args(&[
            "--java",
            fail_jar.java.to_str().unwrap(),
            cp_fix.to_str().unwrap(),
        ])
        .unwrap();
        assert!(
            format!("{:#}", run(&args).unwrap_err()).contains("packing class path JAR dep failed")
        );

        // Modulepath javac & jar failure.
        let mp_fix = dir.path().join("Mp.java");
        fs::write(
            &mp_fix,
            "// ===== file: modulepath/m/module-info.java =====\nmodule m {}\n\
             // ===== file: Main.java =====\nclass Main {}\n",
        )
        .unwrap();
        let fail_mp_javac = make_fake_jdk(&pinned, "modulepath-src", "", "ok");
        let args = parse_verdict_args(&[
            "--java",
            fail_mp_javac.java.to_str().unwrap(),
            mp_fix.to_str().unwrap(),
        ])
        .unwrap();
        assert!(
            format!("{:#}", run(&args).unwrap_err()).contains("compiling module path JAR m failed")
        );
        let fail_mp_jar = make_fake_jdk(&pinned, "", "modulepath", "ok");
        let args = parse_verdict_args(&[
            "--java",
            fail_mp_jar.java.to_str().unwrap(),
            mp_fix.to_str().unwrap(),
        ])
        .unwrap();
        assert!(
            format!("{:#}", run(&args).unwrap_err()).contains("packing module path JAR m failed")
        );

        // Patcharchive javac & jar failure.
        let pa_fix = dir.path().join("Pa.java");
        fs::write(
            &pa_fix,
            "// ===== file: patcharchive/java.base/p/P.java =====\npackage p; class P {}\n\
             // ===== file: Main.java =====\nclass Main {}\n",
        )
        .unwrap();
        let fail_pa_javac = make_fake_jdk(&pinned, "patcharchive-src", "", "ok");
        let args = parse_verdict_args(&[
            "--java",
            fail_pa_javac.java.to_str().unwrap(),
            pa_fix.to_str().unwrap(),
        ])
        .unwrap();
        assert!(
            format!("{:#}", run(&args).unwrap_err())
                .contains("compiling the patch archive of java.base failed")
        );
        let fail_pa_jar = make_fake_jdk(&pinned, "", "patcharchive", "ok");
        let args = parse_verdict_args(&[
            "--java",
            fail_pa_jar.java.to_str().unwrap(),
            pa_fix.to_str().unwrap(),
        ])
        .unwrap();
        assert!(
            format!("{:#}", run(&args).unwrap_err())
                .contains("packing the patch archive of java.base failed")
        );

        // Bad hex prebuilt jar, module-options without MODULE, unpinned processor, non-UTF-8 multi-file, malformed helper.
        let good_jdk = make_fake_jdk(&pinned, "", "", "ok");
        let cases: &[(&str, &[u8], &str)] = &[
            (
                "BadJar.java",
                b"// ===== file: classpath/bad.jar =====\nnot-hex!\n// ===== file: A.java =====\nclass A {}\n",
                "spells no hexadecimal bytes",
            ),
            (
                "ModOpts.java",
                b"//! module-options: :app -nowarn\nclass A {}\n",
                "`module-options:` needs every file to name its build module",
            ),
            (
                "BadProc.java",
                b"//! processors: nonexistent-proc\nclass A {}\n",
                "pins no processor",
            ),
            (
                "NonUtf8Multi.java",
                b"// ===== file: A.java =====\nclass A { char c = '\xff'; }\n// ===== file: B.java =====\nclass B {}\n",
                "whose bytes are no UTF-8 holds one file",
            ),
        ];
        for (name, content, expected) in cases {
            let path = dir.path().join(name);
            fs::write(&path, content).unwrap();
            let args = parse_verdict_args(&[
                "--java",
                good_jdk.java.to_str().unwrap(),
                path.to_str().unwrap(),
            ])
            .unwrap();
            let err = format!("{:#}", run(&args).unwrap_err());
            assert!(err.contains(expected), "{name}: {err}");
        }

        let malformed_jdk = make_fake_jdk(&pinned, "", "", "malformed");
        let simple = dir.path().join("Simple.java");
        fs::write(&simple, "class Simple {}\n").unwrap();
        let args = parse_verdict_args(&[
            "--java",
            malformed_jdk.java.to_str().unwrap(),
            simple.to_str().unwrap(),
        ])
        .unwrap();
        assert!(format!("{:#}", run(&args).unwrap_err()).contains("unexpected helper line"));
    }

    #[cfg(unix)]
    #[test]
    fn verdict_run_resolves_pinned_processors_from_local_cache() {
        const CHILD_ENV: &str = "VLIE_TEST_PROCESSORS_CHILD";
        if let Some(mode) = std::env::var_os(CHILD_ENV) {
            let root = workspace_root().unwrap();
            let pins = vlie_oracle::jdk::pins(&root).unwrap();
            let coordinate = pins
                .processors
                .coordinate("lombok", None)
                .expect("reference.toml pins lombok");
            let parts: Vec<&str> = coordinate.split(':').collect();
            let [group, artifact, version] = parts.as_slice() else {
                panic!("unexpected coordinate {coordinate:?}");
            };
            let jar_name = format!("{artifact}-{version}.jar");
            let home = PathBuf::from(std::env::var_os("HOME").unwrap());
            let empty_zip = b"PK\x05\x06\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00";

            if mode == "maven" {
                let archive = home
                    .join(".m2/repository")
                    .join(group.replace('.', "/"))
                    .join(artifact)
                    .join(version)
                    .join(&jar_name);
                fs::create_dir_all(archive.parent().unwrap()).unwrap();
                fs::write(&archive, empty_zip).unwrap();

                let jdk = make_fake_jdk(&pins.javac.version, "", "", "ok");
                let dir = tempfile::tempdir().unwrap();
                let fixture = dir.path().join("Proc.java");
                fs::write(&fixture, "//! processors: lombok\nclass Proc {}\n").unwrap();
                let args = parse_verdict_args(&[
                    "--java",
                    jdk.java.to_str().unwrap(),
                    fixture.to_str().unwrap(),
                ])
                .unwrap();
                run(&args).unwrap();

                let log = fs::read_to_string(&jdk.log).unwrap();
                let own_compile = log
                    .lines()
                    .find(|line| {
                        (line.starts_with("java\t") || line.starts_with("worker\t"))
                            && line.contains("Proc.java")
                            && !line.contains("--vlie-types-only")
                    })
                    .unwrap_or_else(|| panic!("missing fixture compilation in log:\n{log}"));
                let tokens: Vec<&str> = own_compile.split('\t').collect();
                assert!(tokens.contains(&"-proc:full"), "{own_compile}");
                let proc_path = tokens
                    .windows(2)
                    .find_map(|pair| (pair[0] == "-processorpath").then_some(pair[1]))
                    .unwrap_or_else(|| panic!("missing -processorpath in:\n{own_compile}"));
                assert_eq!(Path::new(proc_path), archive.as_path());
            } else if mode == "gradle" {
                let archive = home
                    .join(".gradle/caches/modules-2/files-2.1")
                    .join(group)
                    .join(artifact)
                    .join(version)
                    .join("hash01")
                    .join(&jar_name);
                fs::create_dir_all(archive.parent().unwrap()).unwrap();
                fs::write(&archive, empty_zip).unwrap();
                assert_eq!(
                    vlie_oracle::jdk::local_archive(coordinate).unwrap(),
                    archive
                );
            } else {
                let err = vlie_oracle::jdk::local_archive(coordinate).unwrap_err();
                assert!(format!("{err:#}").contains("is in neither"), "{err:#}");
            }
            return;
        }

        for mode in ["maven", "gradle", "missing"] {
            let fake_home = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "verdict_runner::cases::verdict_run_resolves_pinned_processors_from_local_cache",
                    "--nocapture",
                ])
                .env(CHILD_ENV, mode)
                .env("HOME", fake_home.path())
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "mode={mode} failed:\nstdout:\n{stdout}\nstderr:\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
