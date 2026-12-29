//! tests: K11002 stdlib-replace-string-default
//! verdict: kotlinc 2.4.20 accept h=7bd5ba4f1083fcda
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun example() = "a".replace("a", "b")
