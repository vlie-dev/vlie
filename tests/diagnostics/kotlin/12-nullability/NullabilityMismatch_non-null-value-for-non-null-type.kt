//! verdict: kotlinc 2.4.20 accept h=8f62959e1bd00039
//! tests: K12001 non-null-value-for-non-null-type
//! expect: none
fun f() {
    val s: String = "x"
}
