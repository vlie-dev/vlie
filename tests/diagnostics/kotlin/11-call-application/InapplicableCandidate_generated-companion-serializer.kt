//! verdict: kotlinc 2.4.20 reject h=28fcb10f9166f0b2 UNRESOLVED_REFERENCE@22:55 UNRESOLVED_REFERENCE@25:41
//! tests: K11003 generated-companion-serializer
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: kotlinx/serialization/Serialization.kt =====
package kotlinx.serialization

annotation class Serializable
interface KSerializer<T>
fun <T> serializer(): KSerializer<T> = TODO()
fun serializer(type: kotlin.reflect.KType): KSerializer<Any?> = TODO()

// ===== file: r09.kt =====
package r09
import kotlinx.serialization.Serializable
import kotlinx.serialization.KSerializer
import kotlinx.serialization.serializer

// Kotlinc 2.4.20 accepts this call with kotlinx-serialization-core 1.10.0
// and the serialization compiler plugin, as recorded in #3089.
@Serializable class R<T>(val data: T? = null)
fun f(s: KSerializer<Any?>): KSerializer<R<Any?>> = R.serializer(s)

class Plain<T>(val data: T? = null)
fun wrong(s: KSerializer<Any?>) { Plain.serializer(s) } //~ K06004
