fun f(gp: (() -> Int)?): Int {
    var g = gp
    if (g != null) {
        val reset = object : Runnable {
            override fun run() {
                g = null
            }
        }
        reset.run()
        return g()
            // ^^^ K17006 anonymous-object-method-write
    }
    return 0
}
