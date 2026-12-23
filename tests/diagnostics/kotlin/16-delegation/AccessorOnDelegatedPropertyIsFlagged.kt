class Cell

class Holder {
    val value: Int by Cell()
                // ^^^^^^^^^ K16010
                   // ^^^^^^ K16016
        get() = field
}
