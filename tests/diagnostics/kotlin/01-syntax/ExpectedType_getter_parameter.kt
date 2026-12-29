//! verdict: kotlinc 2.4.20 reject h=d6abb08669371298 MUST_BE_INITIALIZED@2:1 SYNTAX@3:9 SYNTAX@3:12 SYNTAX@3:12 INITIALIZER_TYPE_MISMATCH@7:26
val a: Int
    get(b: ) = 1
//~^ K02018
//~^^ K01010 getter-parameter

fun after() { val x: Int = "" }
//~^ K08001
