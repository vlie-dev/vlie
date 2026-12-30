// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val argument: List<String Int> = TODO() //~ K01008 second-name

fun afterArgument() { val x: Int = "" } //~ K08001

class Parameter<T U> //~ K01008 second-name

fun afterParameter() { val x: Int = "" } //~ K08001
