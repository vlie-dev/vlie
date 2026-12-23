package p

class Box(val size: Int)

fun use(b: Box) {
    b.size()
    //~^ K06007
}
