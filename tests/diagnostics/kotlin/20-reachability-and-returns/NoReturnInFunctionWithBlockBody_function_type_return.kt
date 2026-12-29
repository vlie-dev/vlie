// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun handler(c: Boolean): () -> Unit {
    if (c) return {}
} //~ K20001 function-type-return
