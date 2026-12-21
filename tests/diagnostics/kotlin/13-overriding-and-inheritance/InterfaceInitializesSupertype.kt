open class Base

interface Bad : Base()
             // ^^^^ K13002

interface Good : Comparable<Good>
