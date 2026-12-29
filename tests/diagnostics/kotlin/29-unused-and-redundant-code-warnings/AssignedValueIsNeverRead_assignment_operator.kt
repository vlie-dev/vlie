//! tests: K29003 binary-assignment-operator
//! tests: K29003 assignment-operator
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ef283b746b02598f CAN_BE_VAL@20:5 CAN_BE_VAL@22:5 CAN_BE_VAL@31:5
import java.util.ArrayList

fun append() {
    val list = mutableListOf<Int>()
    list += 1
}

class Bucket {
    operator fun plusAssign(n: Int) {}
}

fun fill() {
    val bucket = Bucket()
    bucket += 2
    var mutableBucket = Bucket()
    mutableBucket += 2
    var items = ArrayList<Int>()
    items += 3
}

class Box

operator fun Box.plusAssign(n: Int) {}

fun extend() {
    var box = Box()
    box += 1
}
