var names: List<@Label String> = emptyList()
    get
    private set(value) { field = value }

class C {
    var x: Int = 0
        get() = field
        set(v) { field = v }
    val y = 1
}

fun label(value: @Label String): @Label String = value
