fun makeRunner(n: Int): Runnable {
    return object : Runnable {
        override fun run() {
            println("count=$n")
        }
    }
}
