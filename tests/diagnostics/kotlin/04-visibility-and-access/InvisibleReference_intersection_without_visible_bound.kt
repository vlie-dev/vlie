//! verdict: kotlinc 2.5.0 reject h=b442531ed11b512a INVISIBLE_REFERENCE@14:22 INVISIBLE_REFERENCE@14:37
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

abstract class Hidden {
    protected abstract fun read(): String
    protected abstract val text: String
}

interface Unrelated

fun inspect(value: Hidden): String {
    if (value is Unrelated) {
        return value.read() + value.text //~ K04002 invisible-protected-from-unrelated
        //~^ K04002 invisible-protected-from-unrelated
    }
    return ""
}
