//! expect: none
interface Worker {
    suspend fun run()
}

abstract class AsyncWorker : Worker {
    abstract override suspend fun run()
}
