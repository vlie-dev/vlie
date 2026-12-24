class Box {
    fun size() = 1
}

class Holder(val sized: ((Box) -> Int) -> Unit)

fun take(use: (((Box) -> Int) -> Unit) -> Unit) {}

fun structural(uses: List<((Box) -> Int) -> Unit>, extended: List<Box.((Box) -> Int) -> Unit>) {
    take { it { it.size() } }
    take { it { it.missing() } } //~ K06004
    uses.forEach { it { box -> box.missing() } } //~ K06004
    uses.forEach { it({ it.missing() }) } //~ K06004
    uses.forEach { it.invoke { it.missing() } } //~ K06004
    extended.forEach { it(Box()) { it.missing() } } //~ K06004
}

fun named(sized: ((Box) -> Int) -> Unit, on: Box.((Box) -> Int) -> Unit, holder: Holder) {
    sized { it.missing() } //~ K06004
    Box().on { it.missing() } //~ K06004
    holder.sized { it.missing() } //~ K06004
    holder.sized { box -> box.size() }
}

fun mixed(uses: List<(Int, (Box) -> Int) -> Unit>) {
    uses.forEach { it(1) { it.size() } }
    uses.forEach { it(1) { it.missing() } } //~ K06004
}
