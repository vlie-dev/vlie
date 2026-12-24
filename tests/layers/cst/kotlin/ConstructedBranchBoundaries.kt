fun construct(value: Any): Int {
    fun (Int).increment() = this + 1
    val action: () -> Int = when (value) {
        else -> {
            @Suppress("UNCHECKED_CAST")
            val checked = value as () -> Int
            checked
        }
    }
    val count: Int = when {
        else -> {
            val read: () -> Int = { 1 }
            read()
        }
    }
    return (action() + count).increment()
}
