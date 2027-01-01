//! options: -Wextra
//! tests: K20003 on-under-wextra
//! verdict: kotlinc 2.5.0 accept h=f19c6318d6660f15 UNREACHABLE_CODE@8:5
fun use(value: Any?) {}

fun stop() {
    return
    use(1) //~ K20003 on-under-wextra
}
