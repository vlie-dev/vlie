//! verdict: kotlinc 2.5.0 accept h=0238897843d8a3fc
//! language-version: 2.4
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface Parameters<T>
class Scale<T>(val min: T?, val max: T?, val nullValue: T?) { companion object }
fun <T: Comparable<T>> Parameters<*>.continuous(limits: ClosedRange<T>): Scale<T> = TODO()
fun <T: Comparable<T>> Parameters<*>.continuous(limits: ClosedRange<T>, nullValue: T? = null): Scale<T?> = TODO()
fun <T> Parameters<*>.continuous(min: T? = null, max: T? = null): Scale<T> = TODO()
fun <T> Parameters<*>.continuous(min: T? = null, max: T? = null, nullValue: T? = null): Scale<T?> = TODO()
fun <T: Comparable<T>> Scale.Companion.continuousPos(limits: ClosedRange<T>): Scale<T> = TODO()
fun <T> Scale.Companion.continuousPos(min: T? = null, max: T? = null): Scale<T> = TODO()
fun <T> Scale.Companion.continuousPos(min: T? = null, max: T? = null, nullValue: T? = null): Scale<T?> = TODO()
fun <T> assertEquals(expected: T, actual: T) {}
fun scales(mapping: Parameters<Int?>, other: Parameters<Float>) {
    val scale = mapping.continuous(limits = -5..15, nullValue = 3)
    val expected: Scale<Int?> = Scale(-5, 15, 3)
    assertEquals(expected, scale)
    val empty: Scale<Float> = Scale(null, null, null)
    assertEquals(empty, Scale.continuousPos())
    assertEquals(empty, other.continuous())
}
