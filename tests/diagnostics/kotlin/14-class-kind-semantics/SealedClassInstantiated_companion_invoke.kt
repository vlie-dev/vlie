//! tests: K14032 companion-invoke
//! expect: none
sealed class S {
    companion object {
        operator fun invoke(): Int = 1
    }
}

fun make() {
    val x = S()
}
