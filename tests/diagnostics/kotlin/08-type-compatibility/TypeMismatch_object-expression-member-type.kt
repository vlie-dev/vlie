//! verdict: kotlinc 2.4.20 reject h=3d9d99b48cace148 INITIALIZER_TYPE_MISMATCH@4:16
fun f() {
    val o = object { val z: String = "OK" }
    val n: Int = o.z
              // ^^^ K08001 object-expression-member-type
}
