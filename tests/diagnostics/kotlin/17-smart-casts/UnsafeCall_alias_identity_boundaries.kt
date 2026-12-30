//! verdict: kotlinc 2.5.0 reject h=704b0f2cd4180601 UNSAFE_CALL@23:37 UNSAFE_CALL@24:37 UNSAFE_CALL@31:39 UNRESOLVED_REFERENCE@41:55 UNSAFE_CALL@63:53 SMARTCAST_IMPOSSIBLE@73:52 UNSAFE_CALL@93:37 UNSAFE_CALL@112:52 UNSAFE_CALL@123:37
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class TextBox(val text: String?) {
    fun thisAlias() {
        val self = this
        if (self.text != null) println(text.length)
        if (text != null) println(self.text.length)
    }
}

class Delegate(var stored: String?) {
    operator fun getValue(receiver: Any?, property: kotlin.reflect.KProperty<*>): String? = stored
    operator fun setValue(receiver: Any?, property: kotlin.reflect.KProperty<*>, value: String?) {
        stored = value
    }
}

fun delegatedSource(d: Delegate) {
    val source by d
    val copy = source
    if (copy != null) println(source.length) //~ K12004 delegated-alias-source
    if (source != null) println(copy.length) //~ K12004 delegated-alias-source
    if (copy != null) println(copy.length)
}

fun delegatedDestination(d: Delegate, original: String?) {
    var copy by d
    copy = original
    if (original != null) println(copy.length) //~ K12004 delegated-alias-destination
    val read = copy
    if (read != null) println(read.length)
}

class Payload(val contents: Any)

fun qualifiedUnstable(source: Payload): Int {
    var copy = source
    val write = { copy = Payload("a") }
    if (copy.contents is String) return copy.contents.length //~ K06004 unstable-qualified-alias
    write()
    return 0
}

fun qualifiedStable(source: Payload): Int {
    val copy = source
    if (copy.contents is String) return copy.contents.length
    return 0
}

fun classImplicitIt(p: String?) {
    p.let {
        val copy = it
        class Uses { fun length() = if (copy != null) it.length else 0 }
        Uses().length()
    }
}

fun laterLoopWrite(p: Int?) {
    var x = p
    while (true) {
        class Reads { fun value() = if (x != null) x.inc() else 0 } //~ K12004 alias-written-after-loop
        Reads().value()
        break
    }
    x = 1
}

fun laterLoopWriteTyped(p: Int?) {
    var x: Int? = p
    while (true) {
        class Reads { fun value() = if (x != null) x.inc() else 0 } //~ K17005 typed-write-after-loop
        Reads().value()
        break
    }
    x = 1
}

fun noLaterWrite(p: Int?) {
    val x = p
    while (true) {
        class Reads { fun value() = if (x != null) x.inc() else 0 }
        Reads().value()
        break
    }
}

fun differentBranchSources(p: String?, q: String?, condition: Boolean): Int {
    var first: String?
    var second: String?
    if (condition) { first = p; second = p } else { first = q; second = q }
    if (first != null) return second.length //~ K12004 joined-distinct-aliases
    return 0
}

fun sameBranchSource(p: String?, condition: Boolean): Int {
    var first: String?
    var second: String?
    if (condition) { first = p; second = p } else { first = p; second = p }
    if (first != null) return second.length
    return 0
}

fun shadowedImplicitIt(p: String?, q: Int?) {
    p.let {
        val first = it
        val second = it
        q.let {
            class Uses {
                fun length() = if (first != null) second.length else 0
                fun count() = if (first != null) it.inc() else 0 //~ K12004 shadowed-implicit-alias
            }
            Uses().length()
        }
    }
}

fun reassignedBranchSources(p: String?, q: String?, r: String?, condition: Boolean): Int {
    var first = p
    var second = first
    if (condition) { first = q; second = q } else { first = r; second = r }
    if (first != null) return second.length //~ K12004 joined-distinct-aliases
    return 0
}
