//! verdict: kotlinc 2.4.20 reject h=330a5813c0c5c147 UNRESOLVED_REFERENCE@18:59
//! tests: K11003 generated-companion-serializer-local-meta
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: kotlinx/serialization/Serialization.kt =====
package kotlinx.serialization
annotation class MetaSerializable
interface KSerializer<T>
// ===== file: LocalMeta.kt =====
package localmeta
import kotlinx.serialization.MetaSerializable
import kotlinx.serialization.KSerializer

@MetaSerializable annotation class Marker
annotation class Other
@Marker @Other class Box<T>(val value: T)
fun box(s: KSerializer<Int>): KSerializer<Box<Int>> = Box.serializer(s)
