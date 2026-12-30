//! verdict: kotlinc 2.5.0 accept h=7909c7ff7c5397b0
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Use.kt =====
import kotlin.reflect.KProperty

open class KLogging { val logger: String = "" }
class Log { companion object : KLogging() }
fun logLength() = Log.logger.length

class Outer {
    private class Dependency(val project: String, val configuration: String)
    private fun Dependency.link() = buildString {
        append(project)
        append(when (configuration) { "api" -> "-->"; else -> configuration })
    }
}
class Switch { operator fun getValue(t: Any?, p: KProperty<*>): Boolean = false }
open class Cmd { fun switch() = Switch(); fun use(f: Cmd.() -> Unit) = f() }
class Flags : Cmd() {
    val list = Cmd()
    val dates by switch()
    fun run() = use { list.use { println(dates) } }
}
typealias Source = () -> Int
fun Source.twice(): Source = fun() = this() * 2

class PathFinder {
    private class State(val count: Int)
    fun find(): Int {
        val state = State(1)
        return state.findPaths()
    }
    private fun State.findPaths(): Int { enqueueRoots(); return poll() }
    private fun State.enqueueRoots() {}
    private fun State.poll(): Int = count
}
