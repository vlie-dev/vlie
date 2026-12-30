//! tests: K21001 earlier-parameter-default
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun chain(a: Int = 1, b: Int = a, c: () -> Int = { a + b }) = b + c()
