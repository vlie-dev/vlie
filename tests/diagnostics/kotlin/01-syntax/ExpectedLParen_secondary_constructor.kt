//! verdict: kotlinc 2.4.20 reject h=5cc84390361b8fce SYNTAX@3:16 INITIALIZER_TYPE_MISMATCH@7:26
class A {
    constructor { }
//~^ K01007 secondary-constructor
}

fun after() { val x: Int = "" }
//~^ K08001
