//! verdict: kotlinc 2.4.20 accept h=cce1098ff0d3d75f
//! tests: K02024 abstract-external-and-interface
//! expect: none
abstract class Abstract {
    abstract fun withoutBody(): Int
}
interface Contract {
    fun withoutBody(): Int
}
external fun platformFunction(): Int
