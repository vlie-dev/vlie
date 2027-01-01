//! enable: K20003
//! verdict: kotlinc 2.5.0 reject h=2c7634713f937d22 VAL_REASSIGNMENT@14:9 VAL_REASSIGNMENT@22:5 VAL_REASSIGNMENT@56:9 VAL_REASSIGNMENT@70:5 VAL_REASSIGNMENT@77:5 UNINITIALIZED_VARIABLE@84:5 VAL_REASSIGNMENT@91:11 VAL_REASSIGNMENT@96:18 VAL_REASSIGNMENT@102:11
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun catchAfterAssignment() {
    val a: Int
    try {
        run {
            a = 1
            a.inc()
            throw Exception()
        }
    } catch (e: Exception) {
        a = 2 //~ K21002 in-place-write-before-catch
        a.inc()
    }
}

fun normalAfterPossibleAssignment(flag: Boolean) {
    val a: Int
    run { if (flag) a = 1 }
    a = 2 //~ K21002 in-place-possible-assignment
    a.inc()
}

fun normalAfterExceptionalAssignment(flag: Boolean) {
    val a: Int
    run {
        if (flag) {
            a = 1
            throw Exception()
        }
    }
    a = 2
    a.inc()
}

fun catchAfterDeadAssignment() {
    val a: Int
    try {
        run {
            throw Exception()
            a = 1 //~ K20003
        }
    } catch (e: Exception) {
        a = 2
        a.inc()
    }
}

fun nestedAfterAssignment(flag: Boolean) {
    val a: Int
    try {
        run { run { if (flag) { a = 1; throw Exception() } } }
    } catch (e: Exception) {
        a = 2 //~ K21002 in-place-write-before-catch
        a.inc()
    }
}

@OptIn(kotlin.contracts.ExperimentalContracts::class)
inline fun optional(flag: Boolean, block: () -> Unit) {
    kotlin.contracts.contract { callsInPlace(block, kotlin.contracts.InvocationKind.AT_MOST_ONCE) }
    if (flag) block()
}

fun optionalAssignment(flag: Boolean) {
    val a: Int
    optional(flag) { a = 1 }
    a = 2 //~ K21002 in-place-possible-assignment
    a.inc()
}

fun deadAfterRun() {
    val a: Int
    run { a = 1; throw Exception() }
    a = 2 //~ K21002 in-place-write-before-dead-code
//~^ K20003
}

fun deadReadAfterRun() {
    val a: Int
    run { a = 1; throw Exception() }
    a.inc() //~ K21001 non-completing-in-place-lambda
//~^ K20003
}

fun repeatVal() {
    val a: Int
    run { a = 1 }
    run { a = 2 } //~ K21002 in-place-captured-reassignment
}

fun repeatInside() {
    val a: Int
    run { a = 1; a = 2 } //~ K21002 in-place-captured-reassignment
}

fun afterOptional(flag: Boolean) {
    val a: Int
    if (flag) run { a = 1 }
    run { a = 2 } //~ K21002 in-place-captured-reassignment
}

fun validSecondInvocation() {
    val a: Int
    run { a = 1 }
    run { a.inc() }
}
