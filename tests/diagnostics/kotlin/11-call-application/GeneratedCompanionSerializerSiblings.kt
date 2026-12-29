// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: kotlinx/serialization/Serialization.kt =====
package kotlinx.serialization
annotation class Serializable
interface KSerializer<T>
fun <T> serializer(): KSerializer<T> = TODO()
// ===== file: other/Serializable.kt =====
package other
annotation class Serializable
// ===== file: sibling.kt =====
package sibling
import kotlinx.serialization.Serializable as Serial
import kotlinx.serialization.KSerializer
import kotlinx.serialization.serializer

@Serial class PairBox<A, B> {
    companion object Factory {
        fun label(): String = "pair"
    }
}
fun make(a: KSerializer<String>, b: KSerializer<Int>): KSerializer<PairBox<String, Int>> {
    val result = PairBox.serializer(a, b)
    val label: String = PairBox.label()
    return result
}
fun explicit(a: KSerializer<String>, b: KSerializer<Int>): KSerializer<PairBox<String, Int>> =
    PairBox.Factory.serializer(a, b)

@other.Serializable class Unrelated
fun wrong() { Unrelated.serializer() } //~ K06004
