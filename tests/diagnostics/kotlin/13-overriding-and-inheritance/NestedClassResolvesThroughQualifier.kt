//! verdict: kotlinc 2.4.20 reject h=9e77888e946bc6fb NOTHING_TO_OVERRIDE@15:9 ABSTRACT_MEMBER_NOT_IMPLEMENTED@24:5
open class Shape {
    open fun area(): Int = 0
}

// A top-level namesake of the nested `Square`, with a different supertype.
class Square

class Outer {
    class Square : Shape() {
        override fun area(): Int = 1
    }

    class Circle : Shape() {
        override fun radius(): Int = 1 //~ K13003 nested-class
    }
}

interface Measured {
    fun measure(): Int
}

class Holder {
    class Item : Measured { //~ K13005 nested-class-with-a-member-namesake
        class Item {
            fun measure(): Int = 0
        }
    }
}
