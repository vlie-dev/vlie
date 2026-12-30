//! verdict: kotlinc 2.4.20 reject h=3222dd24d374d2c0 NO_ELSE_IN_WHEN@23:32 NO_ELSE_IN_WHEN@27:28 NO_ELSE_IN_WHEN@32:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: p/Platform.kt =====
// MODULE: jvmMain -> refines:commonMain
package p

actual sealed interface Sealed

actual enum class Mode { ONE }

actual class Open
// ===== file: p/Common.kt =====
// MODULE: commonMain ->
package p

expect sealed interface Sealed

expect enum class Mode { ONE }

expect class Open

fun sealedSubject(s: Sealed) = when (s) { //~ K22006 expect-sealed
    is Sealed -> 1
}

fun enumSubject(m: Mode) = when (m) { //~ K22006 expect-enum
    Mode.ONE -> 1
}

fun sealedStatement(s: Sealed) {
    when (s) { //~ K22006 expect-statement
    }
}

fun openStatement(o: Open) {
    when (o) {
    }
}

fun withElse(s: Sealed) = when (s) {
    else -> 1
}
