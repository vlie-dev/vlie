package p

class Holder(val box: Missing)
//~^ K06001

fun nanos(e: String): Int = 1

class User {
    fun nanos(e: String, n: Int): Int = 1

    fun read(h: Holder) {
        h.box.nanos()
    }
}

fun read(h: Holder) {
    h.box.nanos()
}
