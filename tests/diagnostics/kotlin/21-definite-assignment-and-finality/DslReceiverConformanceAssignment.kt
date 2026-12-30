//! verdict: kotlinc 2.5.0 reject h=298c2523839f454d VAL_REASSIGNMENT@26:5
//! tests: K21002 outer-val
//! options: -P plugin:org.jetbrains.kotlin.assignment:annotation=probe.Assignable
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
annotation class Assignable
@Assignable
interface MapProperty<K, V>
fun <K, V> MapProperty<K, V>.assign(value: Map<K, V>) {}
typealias Plugins = MapProperty<String, Int>
class Project(val plugins: String)
abstract class Task {
    abstract val plugins: MapProperty<String, Int>
    abstract val aliases: Plugins
}
inline fun <reified T : Task> Project.register(configure: T.() -> Unit) {}
fun Project.configure() {
    register<Task> {
        plugins = mapOf("a" to 1)
        aliases = mapOf("b" to 2)
    }
}
fun Project.invalid() {
    plugins = "a" //~ K21002 outer-val
}
