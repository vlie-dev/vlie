//! tests: K15001 spread-opt-in
//! verdict: kotlinc 2.5.0 reject h=1e6ab58cedd3e9bc OPT_IN_USAGE_ERROR@30:15 OPT_IN_USAGE_ERROR@33:14
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
@RequiresOptIn
annotation class Unstable

@RequiresOptIn
annotation class Draft

@Unstable
fun unstable() {}

@OptIn(*[Unstable::class])
fun literal() = unstable()

@OptIn(*arrayOf(Draft::class, Unstable::class))
fun array() = unstable()

@OptIn(Draft::class, *[Unstable::class])
fun mixed() = unstable()

@OptIn(markerClass = *[Unstable::class])
fun named() = unstable()

@OptIn((Unstable::class))
fun parenthesized() = unstable()

@OptIn(*[Draft::class])
fun other() = unstable() //~ K15001 spread-other-marker

@Suppress(*["UNUSED"])
fun none() = unstable() //~ K15001 spread-other-marker
