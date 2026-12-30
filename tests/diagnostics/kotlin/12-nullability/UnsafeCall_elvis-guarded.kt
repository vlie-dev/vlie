//! verdict: kotlinc 2.5.0 accept h=2e599b90c69908a1
//! tests: K12004 elvis-guarded
//! expect: none
fun find(): String? = null

fun f() {
    val x: String = find() ?: ""
}
