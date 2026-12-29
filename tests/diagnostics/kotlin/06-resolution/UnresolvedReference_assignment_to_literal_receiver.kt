//! tests: K06004 assignment-to-literal-receiver
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0f09c609eae2b620
package assignment.receiver

class Box {
    var size = 1
    var build: (Int) -> String = { "" }
}

var Box.format: (Int) -> String
    get() = build
    set(value) {
        build = value
    }

class Host {
    var size = "a"
    var build: String = ""
    var format: String = ""

    fun configure(box: Box) {
        box.apply {
            size = 2
            build = { it.plus(1).toString() }
        }
        with(box) {
            val build: (String) -> Int
            build = { it.length }
            size = build("a")
        }
        size = "b"
    }
}

fun configure(box: Box) {
    box.apply {
        format = { it.plus(1).toString() }
    }
}
