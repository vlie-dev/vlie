//! verdict: kotlinc 2.4.20 reject h=f9fab511bc1e1136 SMARTCAST_IMPOSSIBLE@7:29 SMARTCAST_IMPOSSIBLE@15:29 SMARTCAST_IMPOSSIBLE@25:29 SMARTCAST_IMPOSSIBLE@35:29 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@43:27 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@51:27 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@61:27 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@71:27 SMARTCAST_IMPOSSIBLE@78:33 UNSAFE_CALL@89:20 SMARTCAST_IMPOSSIBLE@112:16 SMARTCAST_IMPOSSIBLE@126:28 SMARTCAST_IMPOSSIBLE@137:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun lambdaWrite(p: Any, wider: Any): Int {
    var x: Any = p
    val change = { x = "text"; x = wider }
    if (x is String) return x.length //~ K17005 type-breaking-write
    change()
    return 0
}

fun localFunctionWrite(p: Any, wider: Any): Int {
    var x: Any = p
    fun change() { x = wider }
    if (x is String) return x.length //~ K17005 type-breaking-write
    change()
    return 0
}

fun anonymousWrite(p: Any, wider: Any): Int {
    var x: Any = p
    val change = object {
        fun set() { x = wider }
    }
    if (x is String) return x.length //~ K17005 type-breaking-write
    change.set()
    return 0
}

fun localClassWrite(p: Any, wider: Any): Int {
    var x: Any = p
    class Change {
        fun set() { x = wider }
    }
    if (x is String) return x.length //~ K17005 type-breaking-write
    Change().set()
    return 0
}

fun invokeLambda(p: (() -> Int)?, replacement: (() -> Int)?): Int {
    var x: (() -> Int)? = p
    val change = { x = replacement }
    if (x != null) return x() //~ K17006 type-breaking-write
    change()
    return 0
}

fun invokeLocalFunction(p: (() -> Int)?, replacement: (() -> Int)?): Int {
    var x: (() -> Int)? = p
    fun change() { x = replacement }
    if (x != null) return x() //~ K17006 type-breaking-write
    change()
    return 0
}

fun invokeAnonymous(p: (() -> Int)?, replacement: (() -> Int)?): Int {
    var x: (() -> Int)? = p
    val change = object {
        fun set() { x = replacement }
    }
    if (x != null) return x() //~ K17006 type-breaking-write
    change.set()
    return 0
}

fun invokeLocalClass(p: (() -> Int)?, replacement: (() -> Int)?): Int {
    var x: (() -> Int)? = p
    class Change {
        fun set() { x = replacement }
    }
    if (x != null) return x() //~ K17006 type-breaking-write
    Change().set()
    return 0
}

fun earlierClosure(p: Int?): Int {
    var x: Int? = p
    val read = { if (x != null) x.inc() else 0 } //~ K17005 read-in-earlier-closure
    val change = { x = 1 }
    change()
    return read()
}

fun capturedAlias(p: Int?): Int {
    var x: Int? = p
    val change = { x = 1 }
    if (x != null) {
        val copy = x
        return copy.inc() //~ K12004 nullable-receiver
    }
    change()
    return 0
}

open class Accumulator {
    var total: Int = 0
    operator fun plusAssign(delta: Int) { total += delta }
}
class SpecialAccumulator : Accumulator() {
    val size: Int = 1
}

fun mutatingOperator(p: Accumulator): Int {
    var value: Accumulator = p
    if (value is SpecialAccumulator) {
        val change = object : Runnable {
            override fun run() {
                value += 1
            }
        }
        change.run()
        return value.size //~ K17005 operator-without-stored-type
    }
    return 0
}

open class WithoutOperator
class WithOperator : WithoutOperator() {
    operator fun plusAssign(delta: Int) {}
}

fun subtypeOnlyMutatingOperator(p: WithoutOperator) {
    var value: WithoutOperator = p
    if (value is WithOperator) {
        val change = object {
            fun update() { value += 1 } //~ K17005 operator-requires-smart-cast
        }
        change.update()
    }
}

fun lambdaMutatingOperator(p: Accumulator): Int {
    var value: Accumulator = p
    if (value is SpecialAccumulator) {
        val change = { value += 1 }
        change()
        return value.size //~ K17005 operator-without-stored-type
    }
    return 0
}
