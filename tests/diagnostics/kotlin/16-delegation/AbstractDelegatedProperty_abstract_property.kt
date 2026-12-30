//! tests: K16008 abstract-property
class Cell

abstract class Holder {
    abstract val value: Int by Cell()
                         // ^^^^^^^^^ K16008
                            // ^^^^^^ K16007
}
