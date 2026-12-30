// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
@Target(AnnotationTarget.TYPE)
annotation class Ann

class out
val after: List<out @Ann String>? = null //~ K09018
val before: List<@Ann out String> = TODO() //~ K01008 annotation-before-variance

fun independent() { val x: Int = "" } //~ K08001
