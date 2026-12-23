class Cell

class Holder {
    @Volatile
    var value: Int by Cell()
                // ^^^^^^^^^ K16012
                   // ^^^^^^ K16016
                   // ^^^^^^ K16016
}
