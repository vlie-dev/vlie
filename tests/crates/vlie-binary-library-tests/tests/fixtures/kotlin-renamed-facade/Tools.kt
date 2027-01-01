// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The source of tests/fixtures/kotlin-renamed-facade.jar, compiled with
// `kotlinc Tools.kt -module-name tools`, without its module file, as an
// archive repackaged by a shading tool lacks it.
@file:JvmName("Tools")
@file:Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")

package lib.tools

typealias Row = Map<String, Int>
typealias Later<T> = suspend () -> suspend () -> T

fun renamed(): Int = 1

fun pick(name: String, count: Int): Int = count
fun pick(name: String, other: String): Int = 2
fun pick(name: String, names: List<String>): Int = 3
@JvmName("pickNumbers") fun pick(name: String, numbers: List<Int>): Int = 4
fun <T> pick(name: String, value: T?, other: Row): T? = value

fun java.lang.Integer.wrapped(): Int = 1
fun java.util.List<String>.platform(): Int = 1
fun Int.plain(): Int = 1
fun java.io.Serializable.saved(): Int = 1
fun Cloneable.copied(): Int = 1

fun <T : Any> T.present(): T = this
fun <T> Map<String, T>.named(): T? = null
fun <T> run2(block: Later<T>): Later<T> = block
