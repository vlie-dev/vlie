//! verdict: kotlinc 2.5.0 accept h=d5ade9db4c98042c
//! tests: K02026 typed-or-initialized
//! expect: none
fun f(): Int {
    val x: Int
    x = 1
    val y = 2
    val z by lazy { 3 }
    return x + y + z
}
