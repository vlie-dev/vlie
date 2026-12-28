// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Compiled with kotlinc Factories.kt -module-name qualified-factories.
package lib.api

typealias Al = IllegalStateException
fun Al(n: Int): Int = n

interface Inv {
    companion object {
        operator fun invoke(text: String): String = text
    }
}
fun Inv(n: Int): Int = n

object Obj {
    operator fun invoke(text: String): String = text
}
fun Obj(n: Int): Int = n

abstract class AbsInv {
    companion object {
        operator fun invoke(text: String): String = text
    }
}
fun AbsInv(n: Int): Int = n

fun dup(n: Int): Int = n
