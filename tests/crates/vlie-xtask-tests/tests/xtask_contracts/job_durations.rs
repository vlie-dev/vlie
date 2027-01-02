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

#[test]
fn empty_and_pending_job_inventories_do_not_report_elapsed_time() {
    let pending = json!({"name":"Pending", "conclusion":null, "started_at":null,
        "completed_at":null, "steps":[]});
    let empty = summary(vec![]).unwrap();
    assert!(empty.contains("Completed runner minutes: 0.0"));
    assert!(!empty.contains("Elapsed minutes"));
    assert_eq!(summary(vec![pending]).unwrap(), empty);
}

#[test]
fn malformed_job_and_step_intervals_never_produce_negative_durations() {
    let normal_start = "2027-01-01T10:00:00Z";
    let earlier = "2027-01-01T09:00:00Z";
    let regular = json!({"name":"Job", "conclusion":"success", "started_at":normal_start,
        "completed_at":"2027-01-01T10:02:00Z", "steps":[]});
    assert!(summary(vec![json!({"name":"Job"})]).is_err());
    let mut reversed = regular.clone();
    reversed["completed_at"] = json!(earlier);
    assert!(
        summary(vec![reversed])
            .unwrap_err()
            .to_string()
            .contains("Job completed before")
    );
    let mut bad_step = regular.clone();
    bad_step["steps"] =
        json!([{"name":"Prepare", "started_at":normal_start, "completed_at":earlier}]);
    assert!(
        summary(vec![bad_step])
            .unwrap_err()
            .to_string()
            .contains("Prepare completed before")
    );
    let mut malformed = regular;
    malformed["started_at"] = json!("no timestamp");
    assert!(summary(vec![malformed]).is_err());
}
