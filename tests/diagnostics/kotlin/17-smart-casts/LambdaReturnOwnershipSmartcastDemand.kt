//! verdict: kotlinc 2.4.20 reject h=7fbff88610250101 SMARTCAST_IMPOSSIBLE@17:39 SMARTCAST_IMPOSSIBLE@27:39 SMARTCAST_IMPOSSIBLE@54:53 RETURN_TYPE_MISMATCH@71:13
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package lambdareturns

inline fun runNonNull(block: () -> String): String = block()
inline fun runNullable(block: () -> String?): String? = block()
inline fun runUnit(block: () -> Unit) = block()

class Box {
    var prop: String? = "hi"

    fun innerNullableDoesNotSettleOuterNonNull(): String =
        runNonNull {
            if (prop != null) {
                runNullable {
                    return@runNonNull prop //~ K17001 non-null-lambda-return
                }
            }
            "fallback"
        }

    fun innerUnitDoesNotSettleOuterNonNull(): String =
        runNonNull {
            if (prop != null) {
                runUnit {
                    return@runNonNull prop //~ K17001 non-null-lambda-return
                }
            }
            "fallback"
        }

    fun outerNullableSettlesThroughInnerNonNull(): String? =
        runNullable {
            if (prop != null) {
                runNonNull {
                    return@runNullable prop
                }
            }
            null
        }

    fun loopReturnInNullable(flag: Boolean): String? =
        runNullable {
            while (flag) {
                if (prop != null) return@runNullable prop
            }
            null
        }

    fun loopReturnInNonNull(flag: Boolean): String =
        runNonNull {
            while (flag) {
                if (prop != null) return@runNonNull prop //~ K17001 non-null-lambda-return
            }
            "fallback"
        }

    fun tryTailsAndReturnsInNullable(flag: Boolean): String? =
        runNullable {
            try {
                if (flag && prop != null) return@runNullable prop
                if (prop != null) prop else null
            } catch (_: RuntimeException) {
                if (prop != null) prop else null
            }
        }

    fun tryTailsInNonNull(): String =
        runNonNull {
            try {
                if (prop != null) prop else "a" //~ K17001 non-null-lambda-return
            } catch (_: RuntimeException) {
                if (prop != null) prop else "b" //~ K17001 non-null-lambda-return
            }
        }
}
