//! verdict: kotlinc 2.4.20 reject h=83c7c1a90fc18a63 UNRESOLVED_REFERENCE@23:41 UNRESOLVED_REFERENCE@26:42 UNRESOLVED_REFERENCE@30:60 UNRESOLVED_REFERENCE@32:32 UNRESOLVED_REFERENCE@35:50 UNRESOLVED_REFERENCE@37:52 UNRESOLVED_REFERENCE@40:53 UNRESOLVED_REFERENCE@42:44 UNRESOLVED_REFERENCE@44:38 UNRESOLVED_REFERENCE@46:80 UNRESOLVED_REFERENCE@49:56
//! tests: K11003 generated-companion-serializer-review
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: kotlinx/serialization/Serialization.kt =====
package kotlinx.serialization
import kotlin.reflect.KClass
annotation class Serializable(val with: KClass<*> = Any::class)
annotation class MetaSerializable
interface KSerializer<T>
// ===== file: marker/Meta.kt =====
package marker
import kotlinx.serialization.MetaSerializable
@MetaSerializable annotation class Meta
// ===== file: review.kt =====
package review
import kotlinx.serialization.Serializable
import kotlinx.serialization.KSerializer
import marker.Meta

// Kotlinc 2.4.20 accepts these generated serializer signatures.
@Serializable class B<T : Number>(val a: T)
fun bounded(s: KSerializer<String>) { B.serializer(s) }
interface HasId
@Serializable class W<T : HasId>(val a: T)
fun <T> unbounded(s: KSerializer<T>) = W.serializer(s)

class XS<T>(val s: KSerializer<T>) : KSerializer<Sh<T>>
@Serializable(with = XS::class) interface Sh<T>
fun custom(s: KSerializer<Int>): KSerializer<Sh<Int>> = Sh.serializer(s)
@Serializable interface PlainInterface
fun missing() { PlainInterface.serializer() } //~ K06004

class Plain { @Serializable companion object }
fun self(): KSerializer<Plain.Companion> = Plain.serializer()
@Serializable class Both { @Serializable companion object }
fun priority(): KSerializer<Both.Companion> = Both.serializer()

@Serializable object Singleton
fun singleton(): KSerializer<Singleton> = Singleton.serializer()
@Serializable enum class Choice { A }
fun choice(): KSerializer<Choice> = Choice.serializer()
@Serializable sealed interface Root
fun root(): KSerializer<Root> = Root.serializer()
class Outer { @Serializable class Nested<T>(val value: T) }
fun nested(s: KSerializer<Int>): KSerializer<Outer.Nested<Int>> = Outer.Nested.serializer(s)

@Meta class M<T>(val d: T)
fun meta(s: KSerializer<Int>): KSerializer<M<Int>> = M.serializer(s)
// ===== after edit: marker/Meta.kt =====
package marker
import kotlinx.serialization.MetaSerializable
annotation class Meta
