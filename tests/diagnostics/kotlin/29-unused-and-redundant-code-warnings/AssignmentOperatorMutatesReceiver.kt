//! tests: K29003 assignment-operator
//! enable: K29001, K29002, K29003, K29004
//! expect: none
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
