//! verdict: kotlinc 2.5.0 accept h=149340a8ba58fce2
//! tests: K08001 declared-supertype
//! expect: none
fun f() {
    val a: Any = "a string is an Any"
    val c: CharSequence = "and a CharSequence"
}
