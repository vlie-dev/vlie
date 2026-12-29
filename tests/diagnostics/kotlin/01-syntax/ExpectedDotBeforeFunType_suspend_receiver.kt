//! verdict: kotlinc 2.4.20 reject h=6b879b4e984ff141 MUST_BE_INITIALIZED@2:1 WRONG_MODIFIER_TARGET@2:8 SYNTAX@2:20 SYNTAX@2:33 FUNCTION_DECLARATION_WITH_NO_NAME@2:33 INITIALIZER_TYPE_MISMATCH@5:26
val f: suspend Int () -> Unit = {}
//~^ K01060 suspend-receiver

fun after() { val x: Int = "" }
//~^ K08001
