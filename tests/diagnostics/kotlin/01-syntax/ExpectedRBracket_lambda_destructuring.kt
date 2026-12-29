//! verdict: kotlinc 2.4.20 reject h=f3f20480f84b84a2 UNSUPPORTED_FEATURE@2:32 SYNTAX@2:37 INITIALIZER_TYPE_MISMATCH@8:26
val f: (List<Int>) -> Unit = { [a, b -> }
//~^ K27016
//~^^ K06004
//~^^^ K06004
//~^^^^ K01002 lambda-destructuring

fun after() { val x: Int = "" }
//~^ K08001
