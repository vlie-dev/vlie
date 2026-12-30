//! tests: K21002 labeled-this-initialization
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a6fd7fd106c82a67
class A { val x: Int; init { this@A.x = 1; println(x) } }
class B { val x: Int; init { run { }; this@B.x = 1 }
    fun read() = x }
class C { val x: Int
    constructor() { this@C.x = 1 } }
