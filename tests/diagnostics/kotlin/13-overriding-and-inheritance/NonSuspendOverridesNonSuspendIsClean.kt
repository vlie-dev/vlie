//! expect: none
interface Worker {
    fun run()
}

abstract class SyncWorker : Worker {
    abstract override fun run()
}
