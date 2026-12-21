//! expect: none
fun find(): String? = null

fun f() {
    val x: String = find() ?: ""
}
