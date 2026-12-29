//! verdict: kotlinc 2.4.20 reject h=14d0dacad17d1bb8 VAL_REASSIGNMENT@16:15 ASSIGNMENT_TYPE_MISMATCH@16:21
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// Without the plugin the annotation changes nothing.
// ===== file: Types.kt =====
package org.gradle.api
annotation class SupportsKotlinAssignmentOverloading
@SupportsKotlinAssignmentOverloading
interface Property<T>
interface NameProperty : Property<String>
fun Property<String>.assign(value: String) {}
// ===== file: Use.kt =====
import org.gradle.api.*
class Extension(val label: Property<String>)
fun configure(extension: Extension) {
    extension.label = "a" //~ K21002 assignment-plugin-not-configured
}
