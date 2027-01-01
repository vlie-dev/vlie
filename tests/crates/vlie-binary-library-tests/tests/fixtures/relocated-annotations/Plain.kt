// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package plain.ann

@Target(AnnotationTarget.PROPERTY_GETTER, AnnotationTarget.FIELD)
@Retention(AnnotationRetention.BINARY)
annotation class PlainTag(val id: String)

class Priv {
    @get:PlainTag("ext-getter")
    val String.x: Int get() = 1
    private val x: Int = 3

    @field:PlainTag("priv-field")
    private val y: Int = 4
    val String.y: Int get() = 2
}
