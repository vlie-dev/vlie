// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_xtask::ci::job_durations::summary;

#[test]
fn completed_jobs_report_totals_and_the_longest_step_above_the_target() {
    let task = |name, conclusion, start, end, steps| {
        json!({"name": name, "conclusion": conclusion, "started_at": start,
               "completed_at": end, "steps": steps})
    };
    let start = "2027-01-01T10:00:00Z";
    let step = |name, end| json!({"name": name, "started_at": start, "completed_at": end});
    let jobs = vec![
        task(
            "Tests / Short",
            "success",
            start,
            Some("2027-01-01T10:10:00Z"),
            json!([]),
        ),
        task(
            "Tests / Verify",
            "failure",
            start,
            Some("2027-01-01T10:12:00Z"),
            json!([
                step("Setup", Some("2027-01-01T10:02:00Z")),
                step("Tests", Some("2027-01-01T10:11:00Z")),
                step("Pending", None)
            ]),
        ),
        task(
            "Build / Debug",
            "success",
            start,
            Some("2027-01-01T10:20:00Z"),
            json!([]),
        ),
        task(
            "Tests / Fixture runners",
            "success",
            start,
            Some("2027-01-01T10:15:00Z"),
            json!([]),
        ),
        task(
            "Tests / Other",
            "success",
            "2027-01-01T10:15:00Z",
            Some("2027-01-01T10:30:00Z"),
            json!([]),
        ),
        task(
            "Skipped",
            "skipped",
            start,
            Some("2027-01-01T10:45:00Z"),
            json!([]),
        ),
        json!({"name": "Running", "conclusion": null, "started_at": start,
               "completed_at": null, "steps": []}),
    ];
    let report = summary(jobs).unwrap();
    assert_eq!(
        report,
        concat!(
            "## Job durations\nCompleted runner minutes: 72.0\n",
            "Elapsed minutes through the completed jobs: 30.0\n",
            "\nJobs over the ten-minute target (the main build is exempt):\n",
            "\n| Job | Minutes | Longest step | Step minutes |\n| --- | ---: | --- | ---: |\n",
            "| Tests / Fixture runners | 15.0 | — | — |\n",
            "| Tests / Other | 15.0 | — | — |\n",
            "| Tests / Verify | 12.0 | Tests | 11.0 |\n",
        )
    );
}
