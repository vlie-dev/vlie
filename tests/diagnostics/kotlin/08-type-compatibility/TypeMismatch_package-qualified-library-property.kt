//! verdict: kotlinc 2.5.0 reject h=57d37bde7fd5b3ac INITIALIZER_TYPE_MISMATCH@8:36
fun valid() {
    val half: Double = kotlin.math.PI
    val whole: Int = kotlin.math.PI.toInt()
}

fun invalid() {
    val text: String = kotlin.math.PI
//                     ^ K08001 library-property-type
}
