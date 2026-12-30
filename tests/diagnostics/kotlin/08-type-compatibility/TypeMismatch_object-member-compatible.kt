//! verdict: kotlinc 2.5.0 accept h=6c62627a32b7857c
//! tests: K08001 object-member-compatible
//! expect: none
fun f() {
    val o = object { val z: String = "OK" }
    val s: String = o.z
}
