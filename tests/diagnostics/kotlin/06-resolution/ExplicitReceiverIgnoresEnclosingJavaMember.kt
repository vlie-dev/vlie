//! verdict: kotlinc 2.4.20 reject h=abe6e9fe0920aeb1 INITIALIZER_TYPE_MISMATCH@13:33
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import java.util.Properties

interface ObjectFactory
interface Property<V>

inline fun <reified V : Any> ObjectFactory.getProperty(defaultValue: Any? = null): Property<V> = TODO()

abstract class Holder(private val objects: ObjectFactory) : Properties() {
    val prefix: Property<String> = objects.getProperty("shadow")
    val wrong: Property<String> = this.getProperty("shadow") //~ K08001
}
