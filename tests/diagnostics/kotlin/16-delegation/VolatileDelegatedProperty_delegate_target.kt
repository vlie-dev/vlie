//! tests: K16012 delegate-target
//! tests: K16012 stdlib-annotation
class Cell

class Holder {
    @delegate:Volatile
 // ^^^^^^^^^^^^^^^^^^ K16012
    var value: Int by Cell()
                   // ^^^^^^ K16007
                   // ^^^^^^ K16007
}
