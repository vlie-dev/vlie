val typed: List<Int>
    field: MutableList<Int> = mutableListOf()
val inferred: List<Int>
    field = mutableListOf()
val ordinary: Int = 0
    get() = field

abstract class Properties {
    val uninitialized: Int
    var uninitializedVar: Int
    val initialized: Int = 0
    val delegated: Int by lazy { 0 }
    lateinit var deferred: String
    abstract val abstractValue: Int
    val computed: Int get() = 0
    val Int.extension: Int get() = 0
    val explicit: List<Int>
        field = mutableListOf()
}
