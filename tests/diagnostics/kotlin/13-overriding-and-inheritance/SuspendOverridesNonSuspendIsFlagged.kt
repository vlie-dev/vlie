interface Worker {
    fun run()
}

abstract class AsyncWorker : Worker {
    abstract override suspend fun run()
                               // ^^^ K13010
}
