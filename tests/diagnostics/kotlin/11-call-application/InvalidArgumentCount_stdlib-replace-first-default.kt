//! tests: K11002 stdlib-replace-first-default
//! verdict: kotlinc 2.4.20 accept h=e90310813cdd8c41
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun example() = "a".replaceFirst("a", "b")
