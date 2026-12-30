//! tests: K12004 nullable-type-parameter-to-string-safe-let
//! verdict: kotlinc 2.4.20 accept h=a6b8c927fd338223
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Editor<T>(private val transform: (String) -> T?) {
    fun parse(text: String?): T? {
        return text?.takeIf { it.isNotEmpty() }
            ?.let {
                val value = transform(it)
                val stringValue = value.toString()
                if (stringValue != it) null else value
            }
    }
}

fun format(value: Any?, display: Boolean): String = when (display) {
    true -> value.toString()
    false -> ""
}
