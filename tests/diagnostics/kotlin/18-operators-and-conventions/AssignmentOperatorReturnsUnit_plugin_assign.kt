//! options: -P plugin:org.jetbrains.kotlin.assignment:annotation=org.gradle.api.SupportsKotlinAssignmentOverloading
//! verdict: kotlinc 2.4.20 reject h=a83737bae01ff0a4 CALL_ERROR_ASSIGN_METHOD_SHOULD_RETURN_UNIT@16:21
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// `assign`, which the assignment plugin calls for `=`, returns `Unit`.
// ===== file: Types.kt =====
package org.gradle.api
annotation class SupportsKotlinAssignmentOverloading
@SupportsKotlinAssignmentOverloading
class Property
fun Any.assign(value: String): Int = 0
// ===== file: Use.kt =====
import org.gradle.api.*
class Extension(val label: Property)
fun configure(extension: Extension) {
    extension.label = "a" //~ K18001 plugin-assign
}
