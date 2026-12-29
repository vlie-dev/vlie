//! verdict: kotlinc 2.4.20 reject h=e2e377eb66187e80 INVISIBLE_SETTER@10:14
//! tests: K04003 via-this-subclass
open class Base {
    var value: Int = 0
        private set
}

class Sub : Base() {
    fun update() {
        this.value = 3
          // ^^^^^ K04003
    }
}
