//! tests: K13002 class-initialized
open class Base

interface Bad : Base()
             // ^^^^ K13002

interface Good : Comparable<Good>
