//! verdict: kotlinc 2.5.0 accept h=b23a97c69a0a08e6
//! expect: none
//! tests: K06004 reified-class-reference-receiver
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KClass
import kotlin.reflect.KFunction

val <T : Any> KClass<T>.primary: KFunction<T>? get() = null
inline fun <reified T : Any> copy(): T =
    T::class.primary!!.run { callBy(parameters.associateWith { null }) }
inline fun <reified T : Any> reference(): KClass<T> = T::class
fun valueReference(value: String): KClass<out String> = value::class
inline fun <reified T : Any> shadow(T: String): KClass<out String> = T::class
