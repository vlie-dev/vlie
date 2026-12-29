abstract class Base

@JvmInline
value class V(val x: Int) : Base()
                         // ^^^^ K14026 abstract-class
