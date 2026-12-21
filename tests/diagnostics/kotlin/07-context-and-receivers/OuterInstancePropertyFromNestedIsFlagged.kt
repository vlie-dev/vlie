class Outer {
    val o: Int = 1
    class Nested {
        val r: Int = o
                  // ^ K07004
    }
}
