//! verdict: kotlinc 2.5.0 reject h=b97b38b1ea60e1c0 UNRESOLVED_REFERENCE@16:15 UNRESOLVED_REFERENCE@21:12 UNRESOLVED_REFERENCE@28:16 UNRESOLVED_REFERENCE@39:21 UNRESOLVED_REFERENCE@43:24
//! tests: K06004 unresolved-member-call
//! tests: K06004 missing-in-receiver-tower
//! tests: K06004 unresolved-member
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KProperty

interface H { fun ok(x: Any): Boolean = true }
object Noop : H
open class Flowing : H
fun loop() {
    for (hooks in listOf(Noop, Flowing())) {
        hooks.ok(1)
        hooks.missing() //~ K06004
    }
}
fun <T> result(d: () -> T): T {
    val answer = runCatching { d() }
    answer.missing() //~ K06004
    return answer.getOrElse { throw it }
}
class Outer {
    private class Dependency(val project: String)
    private fun Dependency.link() = buildString {
        append(project)
        append(missing) //~ K06004
    }
}
class Switch { operator fun getValue(t: Any?, p: KProperty<*>): Boolean = false }
open class Cmd { fun switch() = Switch(); fun use(f: Cmd.() -> Unit) = f() }
class Flags : Cmd() {
    val list = Cmd()
    val dates by switch()
    fun run() = use {
        list.use {
            println(dates)
            println(missing) //~ K06004
        }
    }
}
fun String.invalid() = this() //~ K06004
