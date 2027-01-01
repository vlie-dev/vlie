// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Compile with Kotlin 2.4.20: kotlinc Box.kt -d ../second.jar
package p

@JvmInline value class Token(val n: Int)

class Box {
    fun extra(): Int = 0
    val size: Int = 1
    var count: Int = 0
    @JvmField val flag: Int = 1
    @JvmName("renamed") fun ping(n: Int): Int = n
    fun take(t: Token): Int = t.n
    fun nextBytes(n: Int): Int = n
    fun nextBytes(buffer: ByteArray): Int = buffer.size
}
