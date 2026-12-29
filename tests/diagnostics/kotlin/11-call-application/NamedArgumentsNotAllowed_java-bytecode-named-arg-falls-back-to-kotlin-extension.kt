//! tests: K11006 java-bytecode-named-arg-falls-back-to-kotlin-extension
//! verdict: kotlinc 2.4.20 accept h=ce2df8e756bc5bc0
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun StringBuilder.append(label: String, count: Int = 1): StringBuilder {
    repeat(count) { append(label) }
    return this
}

fun use(sb: StringBuilder): StringBuilder = sb.append(label = "ok")
