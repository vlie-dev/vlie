object Holder {
    const val ALLOWED: Int = 1

    val computed: Int
        get() {
            const val IN_GETTER: Int = 2 //~ K02014 const-in-accessor
            return IN_GETTER
        }

    var mutable: Int = 0
        set(value) {
            const val IN_SETTER: Int = 3 //~ K02014 const-in-accessor
            field = value + IN_SETTER
        }

    init {
        const val IN_INIT: Int = 4 //~ K02014 const-in-init
        val used = IN_INIT
        if (used == 0) {}
    }

    val fromLambda: () -> Int = {
        const val IN_LAMBDA: Int = 5 //~ K02014 const-in-lambda
        IN_LAMBDA
    }
}
