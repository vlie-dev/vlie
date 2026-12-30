//! verdict: kotlinc 2.4.20 reject h=8f8b284b98e00c7d SYNTAX@3:15 SYNTAX@3:15 SYNTAX@5:33 SYNTAX@5:33 SYNTAX@9:22 SYNTAX@9:22
// Each place of a supertype list names a type, and the body stays.
class Empty : {} //~ K01033 missing-type

class TrailingComma : Runnable, { //~ K01033 missing-type
    override fun run() {}
}

val value = object : {} //~ K01033 missing-type
