// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package fixture

class Pair<A, B>(val first: A, val second: B)
enum class KotlinChoice(val count: Int) {
    A(1), B;
    constructor() : this(0)
}

fun buildString(block: StringBuilder.() -> Unit): String = StringBuilder().apply(block).toString()
class Token
val Token.javaPrimitiveType: Int get() = 0
