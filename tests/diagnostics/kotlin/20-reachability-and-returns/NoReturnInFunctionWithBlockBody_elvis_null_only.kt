//! verdict: kotlinc 2.5.0 reject h=cfa19c26b92874c8 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@44:1 UNINITIALIZED_VARIABLE@49:12
//! tests: K20001 null-only-elvis-returns
//! from: controlFlowAnalysis/definiteReturn/elvisOperator.kt
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun alwaysNull(): Nothing? = null

fun literalNull(): Int {
    null ?: return 1
}

fun inferredNull(): Int {
    run { null } ?: return 2
}

fun explicitNull(): Int {
    run<Nothing?> { null } ?: return 3
}

fun declaredNull(): Int {
    alwaysNull() ?: return 4
}

fun nestedRun(): Int {
    run {
        run { null } ?: return 5
    }
}

typealias NullResult = Nothing?

fun aliasNull(value: NullResult): Int {
    value ?: return 7
}

fun knownNull(value: String?): Int {
    if (value != null) return 8
    value ?: return 9
}

fun mayComplete(text: String?): Int {
    run { text } ?: return 6
} //~ K20001 in-place-lambda-completes

fun maySkipAssignment(): Int {
    val assigned: Int
    run { null } ?: run { assigned = 10 }
    return assigned //~ K21001 assigned-on-one-path
}

fun mustAssign(): Int {
    val assigned: Int
    run<Nothing?> { null } ?: run { assigned = 11 }
    return assigned
}
