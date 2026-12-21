class Cell

class Holder {
    val value: Int by Cell()
                // ^^^^^^^^^ K16003
                   // ^^^^^^ K16007
        get() = field
}
