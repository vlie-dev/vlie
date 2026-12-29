//! verdict: kotlinc 2.4.20 accept h=3f5fa3b3738d9b5d
//! tests: K12002 null-literal-for-nullable-type
//! expect: none
fun f() {
    val s: String? = null
}
