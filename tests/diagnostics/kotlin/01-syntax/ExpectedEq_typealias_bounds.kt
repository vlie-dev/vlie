//! verdict: kotlinc 2.4.20 reject h=e6945550927d8925 SYNTAX@2:16 INITIALIZER_TYPE_MISMATCH@5:26
typealias A<T> where T : Any = List<T>
//~^ K01018 typealias-bounds

fun after() { val x: Int = "" }
//~^ K08001
