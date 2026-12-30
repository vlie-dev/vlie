//! verdict: kotlinc 2.5.0 accept h=1ad651d4e24fcb55
//! expect: none
//! tests: K06004 anonymous-supertype-argument-classifier
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

abstract class Rule(val info: About) {
    class About(val maintainer: String)
}
class About(val n: Int)
fun make(): Rule = object : Rule(info = About("m")) {}
fun local(): Rule {
    class About(val n: Int)
    return object : Rule(About("m")) {}
}
fun nested(): Rule = object : Rule(run {
    val about: About = About("m")
    about
}) {}
fun localInside(): Rule = object : Rule(run {
    class About(val i: Int)
    val own = About(1)
    Rule.About(own.i.toString())
}) {}
abstract class LengthRule(val count: Int) { class About(val text: String) }
fun captured(): LengthRule {
    val About: (String) -> String = { it }
    val factory = object {
        fun create(): LengthRule = object : LengthRule(About("m").length) {}
    }
    return factory.create()
}
