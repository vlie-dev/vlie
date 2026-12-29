//! tests: K16010 getter-body
class Cell

class Holder {
    val value: Int by Cell()
                // ^^^^^^^^^ K16010
                   // ^^^^^^ K16007
        get() = field
}
