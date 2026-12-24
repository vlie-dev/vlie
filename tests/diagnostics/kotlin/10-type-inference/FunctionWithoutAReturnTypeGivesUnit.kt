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
