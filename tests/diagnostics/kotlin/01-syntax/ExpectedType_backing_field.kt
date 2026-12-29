//! verdict: kotlinc 2.4.20 reject h=85d9f54ec100293f INCONSISTENT_BACKING_FIELD_TYPE@2:1 SYNTAX@3:12 SYNTAX@3:12 INITIALIZER_TYPE_MISMATCH@6:26
val a: Any
    field: = 1
//~^ K01010 backing-field

fun after() { val x: Int = "" }
//~^ K08001
