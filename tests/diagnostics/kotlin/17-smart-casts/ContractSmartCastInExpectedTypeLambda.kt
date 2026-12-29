// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package contractlambda

private val P: (String, String?) -> List<String> =
    { _, value -> if (value.isNullOrBlank()) listOf("unset") else listOf(value) }

private val Bad: (String, String?) -> List<String> =
    { _, value -> listOf(value) } //~ K08001

fun keep(): Any = listOf(P, Bad)
