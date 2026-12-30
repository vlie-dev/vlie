//! tests: K13010 suspend-over-plain
//! verdict: kotlinc 2.5.0 reject h=f43fd59001b8ec5e NON_SUSPEND_OVERRIDDEN_BY_SUSPEND@8:35
interface Worker {
    fun run()
}

abstract class AsyncWorker : Worker {
    abstract override suspend fun run()
                               // ^^^ K13010
}
