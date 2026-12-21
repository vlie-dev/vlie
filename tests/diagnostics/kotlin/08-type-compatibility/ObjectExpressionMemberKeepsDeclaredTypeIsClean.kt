//! expect: none
fun f() {
    val o = object { val z: String = "OK" }
    val s: String = o.z
}
