//! options: -P plugin:org.jetbrains.kotlin.assignment:annotation=org.gradle.api.SupportsKotlinAssignmentOverloading
//! verdict: kotlinc 2.4.20 reject h=4d62bd62980e6a91 VAL_REASSIGNMENT@16:5 VAL_REASSIGNMENT@18:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// The plugin turns no write of a local or a parameter into a call.
// ===== file: Types.kt =====
package org.gradle.api
annotation class SupportsKotlinAssignmentOverloading
@SupportsKotlinAssignmentOverloading
interface Property<T>
interface NameProperty : Property<String>
fun Property<String>.assign(value: String) {}
// ===== file: Use.kt =====
import org.gradle.api.*
fun configure(given: Property<String>, other: Property<String>) {
    given = other //~ K21002 local-under-assignment-plugin
    val held = given
    held = other //~ K21002 local-under-assignment-plugin
}
