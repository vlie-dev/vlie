//! tests: K21002 overloaded-assignment
//! expect: none
//! options: -P plugin:org.jetbrains.kotlin.assignment:annotation=org.gradle.api.SupportsKotlinAssignmentOverloading
//! verdict: kotlinc 2.4.20 accept h=563da50f1e587901
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// `=` on a `val` of an annotated class calls `assign`.
// ===== file: Types.kt =====
package org.gradle.api
annotation class SupportsKotlinAssignmentOverloading
@SupportsKotlinAssignmentOverloading
interface Property<T>
interface NameProperty : Property<String>
fun Property<String>.assign(value: String) {}
// ===== file: Task.java =====
import org.gradle.api.NameProperty;
public class Task {
    public final NameProperty title = null;
    public NameProperty getName() { return null; }
}
// ===== file: Use.kt =====
import org.gradle.api.*
class Extension(val label: Property<String>, val name: NameProperty)
val top: Property<String>? = null
val Extension.alias: NameProperty get() = name
fun configure(extension: Extension, task: Task, names: NameProperty) {
    extension.label = "a"
    extension.name = "b"
    extension.alias = "c"
    task.name = "d"
    task.title = "e"
    with(extension) { label = "f" }
}
class Mutable(var held: Property<String>) {
    fun replace(other: Property<String>) {
        held = other
    }
}
class Initialized(val label: Property<String>) {
    val own: Property<String> = label
    init {
        label = "g"
        own = "h"
    }
    fun set() {
        this.own = "i"
    }
}
