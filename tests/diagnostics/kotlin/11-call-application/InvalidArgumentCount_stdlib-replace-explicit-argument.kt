//! tests: K11002 stdlib-replace-explicit-argument
//! verdict: kotlinc 2.4.20 accept h=b5b1229e581163b1
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun example() = "a".replace("a", "b", false)
