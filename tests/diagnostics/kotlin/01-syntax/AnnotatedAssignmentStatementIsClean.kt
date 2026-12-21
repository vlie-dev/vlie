//! expect: none
fun update() {
    var value = 0
    @Suppress("UNUSED_VALUE")
    value = 1
    check(value == 1)
}
