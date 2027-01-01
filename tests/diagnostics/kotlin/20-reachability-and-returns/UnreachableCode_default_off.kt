//! tests: K20003 off-without-wextra
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=02da5db6075e6b7d
fun use(value: Any?) {}

fun stop() {
    return
    use(1)
}
