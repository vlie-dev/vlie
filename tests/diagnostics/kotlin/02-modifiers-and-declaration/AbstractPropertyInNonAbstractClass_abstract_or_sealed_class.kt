//! verdict: kotlinc 2.4.20 accept h=179970de67d11210
//! tests: K02019 abstract-or-sealed-class
//! expect: none
abstract class Abs {
    abstract val x: Int
}
sealed class Sealed {
    abstract val y: Int
}
interface Contract {
    abstract val z: Int
}
