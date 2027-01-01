// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work counters for parsing, positioning, and the syntax validator.

vlie_runtime::work_counters! {
    FULL_PARSES (Parsing) => "full_parses", "Executions of the full-parse query.";
    DIET_PARSES (Parsing) => "diet_parses", "Executions of the diet-parse query.";
    PARSE_EVENTS (Parsing) => "parse_events", "Events the parser emitted while building trees.";
    ROLLBACKS (Parsing) => "rollbacks", "Speculative parses the parser took back.";
    EVENTS_DISCARDED (Parsing) => "events_discarded", "Events of speculative parses the parser took back.";
    POSITION_STEPS (Parsing) => "position_steps", "Children a lookup of the token at an offset read on its way down a tree.";
    SYNTAX_CHECK_FILES (SemanticChecks) => "syntax_check_files", "Files the syntax validator walked.";
    SYNTAX_CHECK_VISITS (SemanticChecks) => "syntax_check_visits", "Node visits made by the syntax validator's checks.";
}
