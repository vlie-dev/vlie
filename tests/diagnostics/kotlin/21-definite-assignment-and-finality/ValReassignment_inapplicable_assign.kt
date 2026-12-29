//! tests: K21002 inapplicable-assign
//! options: -P plugin:org.jetbrains.kotlin.assignment:annotation=org.gradle.api.SupportsKotlinAssignmentOverloading
//! verdict: kotlinc 2.4.20 reject h=9bf7c0eee1a9410a NO_APPLICABLE_ASSIGN_METHOD@23:21 ARGUMENT_TYPE_MISMATCH@23:23 UNRESOLVED_REFERENCE_WRONG_RECEIVER@24:5 NO_APPLICABLE_ASSIGN_METHOD@24:21 NO_APPLICABLE_ASSIGN_METHOD@25:22 ARGUMENT_TYPE_MISMATCH@25:24
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// The write is the call of `assign`, so a call no function takes is
// what is reported.
// ===== file: Types.kt =====
package org.gradle.api
annotation class SupportsKotlinAssignmentOverloading
@SupportsKotlinAssignmentOverloading
interface Property<T>
interface NameProperty : Property<String>
fun Property<String>.assign(value: String) {}
@SupportsKotlinAssignmentOverloading
class Empty
@SupportsKotlinAssignmentOverloading
class Member { fun assign(value: String) {} }
// ===== file: Use.kt =====
import org.gradle.api.*
class Extension(val label: Property<String>, val empty: Empty, val member: Member)
fun configure(extension: Extension) {
    extension.label = 1 //~ K11003
    extension.empty = "a" //~ K06011
    extension.member = 1 //~ K11003 assignment-plugin-argument
}
