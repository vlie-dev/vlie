interface HasComponentsA {
    operator fun component1(): Int
    operator fun component2(): Int
}
interface HasComponentsB {
    operator fun component1(): String
    operator fun component2(): String
}
interface BothComponents : HasComponentsA, HasComponentsB

fun use(x: BothComponents) {
    val (a, b) = x
              // ^ K06015
              // ^ K06015
}
