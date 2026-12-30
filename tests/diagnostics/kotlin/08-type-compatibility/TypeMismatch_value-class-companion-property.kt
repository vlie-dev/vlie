//! tests: K08001 value-class-companion-property
//! verdict: kotlinc 2.4.20 reject h=1b85bbcbe990944e INITIALIZER_TYPE_MISMATCH@21:22 NONE_APPLICABLE@23:9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.time.Duration

fun total(step: Duration): Duration {
    var sum = Duration.ZERO
    sum += step
    return sum
}

fun accepted(): Duration {
    val zero: Duration = Duration.ZERO
    val infinite: Duration = Duration.INFINITE
    val viaCompanion: Duration = Duration.Companion.ZERO
    return zero + infinite + viaCompanion
}

fun rejected() {
    val asLong: Long = Duration.ZERO //~ K08001
    var sum = Duration.ZERO
    sum *= 1L //~ K11003
}
