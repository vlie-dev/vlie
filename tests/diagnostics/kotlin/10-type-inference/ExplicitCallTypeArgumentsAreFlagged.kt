fun <T> one(value: T): T = value

fun written() {
    val number: Int = one<String>("a")
                   // ^^^^^^^^^^^^^^^^ K08001 the-written-type-argument-decides-the-result
}

class Box<T>(val value: T)

fun writtenOnConstruction() {
    val number: Int = Box<String>("a").value
                   // ^^^^^^^^^^^^^^^^^^^^^^ K08001 a-construction-has-its-written-type-arguments
}
