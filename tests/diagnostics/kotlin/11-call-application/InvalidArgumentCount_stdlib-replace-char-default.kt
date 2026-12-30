//! tests: K11002 stdlib-replace-char-default
//! verdict: kotlinc 2.5.0 accept h=f34a88282693aed1
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun example() = "a".replace('a', 'b')
