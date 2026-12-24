//! expect: none
class Box {
    fun size() = 1
}

class Sizes : ArrayList<(Box) -> Int>() {
    init {
        add { it.size() }
        add { box -> box.size() }
        add(0) { it.size() }
        this.add { it.size() }
    }
}

open class Slots<T> {
    fun put(value: T) {}

    fun put(index: Int, value: T) {}
}

class Tasks : Slots<() -> Int>() {
    fun fill() {
        put { 1 }
        put(0) { 1 }
    }
}
