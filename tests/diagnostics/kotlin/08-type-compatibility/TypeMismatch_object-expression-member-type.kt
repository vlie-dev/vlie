//! verdict: kotlinc 2.5.0 reject h=3d9d99b48cace148 INITIALIZER_TYPE_MISMATCH@4:20
fun f() {
    val o = object { val z: String = "OK" }
    val n: Int = o.z
              // ^^^ K08001 object-expression-member-type
}
