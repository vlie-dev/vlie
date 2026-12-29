//! tests: K11002 package-qualified-binary-alias-constructor
//! verdict: kotlinc 2.4.20 accept h=58bef0c65cebb53a
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun message() = kotlin.coroutines.cancellation.CancellationException("x")
fun noMessage() = kotlin.coroutines.cancellation.CancellationException()
