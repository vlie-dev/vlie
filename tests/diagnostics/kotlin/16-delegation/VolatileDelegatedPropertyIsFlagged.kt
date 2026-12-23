class Cell

class Holder {
    @Volatile
    var value: Int by Cell()
                // ^^^^^^^^^ K16012
                   // ^^^^^^ K16007
                   // ^^^^^^ K16007
}
