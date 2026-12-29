//! verdict: kotlinc 2.4.20 accept h=87bcd590ff92cd06
//! tests: K12001 nullable-target
//! expect: none
fun find(): String? = null

fun f() {
    val x: String? = find()
}
