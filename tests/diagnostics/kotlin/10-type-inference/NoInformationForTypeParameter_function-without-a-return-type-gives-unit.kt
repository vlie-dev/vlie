//! verdict: kotlinc 2.5.0 reject h=a6d6bb7218907978 INITIALIZER_TYPE_MISMATCH@14:24 INITIALIZER_TYPE_MISMATCH@15:23 INITIALIZER_TYPE_MISMATCH@16:24 UNRESOLVED_REFERENCE@18:12
//! tests: K10003 function-without-a-return-type-gives-unit
fun plain() {}

fun given(count: Int) {}

fun calling(action: () -> Int) {}

fun written(): Unit {}

val taken: Unit = plain()

fun flagged() {
    val text: String = plain() //~ K08001
    val number: Int = given(1) //~ K08001
    val same: String = written() //~ K08001
    val result = calling { 1 }
    result.missing() //~ K06004
}
