//! expect: none
//! tests: K02027 interface-accessor-local-properties
interface Options {
    val options: List<String>
        get() {
            val first = "first"
            val second = first.uppercase()
            return listOf(first, second)
        }

    val computed: Int
        get() = run {
            val nested = 1
            nested + 1
        }

    var count: Int
        get() {
            val base = 0
            return if (base == 0) {
                val inner = base + 1
                inner
            } else {
                base
            }
        }
        set(value) {
            val adjusted = value + 1
            if (adjusted > 0) {
                val clamped = adjusted
                sink(clamped)
            }
        }

    fun sink(value: Int)
}
