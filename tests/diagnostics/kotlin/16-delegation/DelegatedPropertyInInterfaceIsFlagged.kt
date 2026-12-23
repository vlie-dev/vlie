class Cell

interface Holder {
    val value: Int by Cell()
                // ^^^^^^^^^ K16003
                   // ^^^^^^ K16016
}
