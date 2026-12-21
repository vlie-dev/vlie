interface Worker {
    suspend fun run()
}

abstract class SyncWorker : Worker {
    abstract override fun run()
                       // ^^^ K13010
}
