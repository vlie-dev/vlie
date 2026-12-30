//! tests: K32001 beside-suppression-annotation
typealias Suppress = missing.Other
//                           ^^^^^ K06001 alias-of-unknown-type

@Suppress("DIVISION_BY_ZERO") val other = 1 / 0
//                                        ^^^^^ K32001 beside-suppression-annotation
@kotlin.Suppress("DIVISION_BY_ZERO") val qualified = 1 / 0
