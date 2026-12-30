//! verdict: kotlinc 2.5.0 accept h=158cbc954fba3c4b
//! expect: none
//! tests: K04002 intersection-visible
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

abstract class Hidden {
    protected abstract fun read(): String
    protected abstract val text: String
}

interface Visible {
    fun read(): String
    val text: String
}

fun inspect(value: Hidden): String {
    if (value is Visible) return value.read() + value.text
    return ""
}
