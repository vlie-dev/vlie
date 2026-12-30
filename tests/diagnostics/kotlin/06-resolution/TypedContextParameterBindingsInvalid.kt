//! verdict: kotlinc 2.5.0 reject h=9c787d805fd6ab99 UNRESOLVED_REFERENCE@7:25
//! tests: K06004 typed-context-parameter-invalid
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

context(project: String)
fun invalid() { project.missing() } //~ K06004
