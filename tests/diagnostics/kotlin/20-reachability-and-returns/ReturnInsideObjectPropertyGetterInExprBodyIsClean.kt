//! expect: none
//! verdict: kotlinc 2.4.20 accept h=fc73305b87f21cde
fun f() = object {
    val value: Int
        get() {
            return 5
        }
}
