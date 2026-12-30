//! verdict: kotlinc 2.5.0 reject h=1e4aa267b5c5ac58 UNRESOLVED_REFERENCE@12:37 UNRESOLVED_REFERENCE@13:45 UNRESOLVED_REFERENCE@14:17
//! tests: K06004 unavailable-anonymous-classifier
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

abstract class Rule(val info: About) {
    class About(val maintainer: String)
}
interface Interface {
    class Unavailable(val value: String)
}
fun missing(): Rule = object : Rule(Missing("m")) {} //~ K06004
fun interfaceMember(): Rule = object : Rule(Unavailable("m")), Interface {} //~ K06004
fun outside() = About("m") //~ K06004
