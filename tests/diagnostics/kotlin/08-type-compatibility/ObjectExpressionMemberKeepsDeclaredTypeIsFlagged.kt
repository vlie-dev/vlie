fun f() {
    val o = object { val z: String = "OK" }
    val n: Int = o.z
              // ^^^ K08001 object-expression-member-type
}
