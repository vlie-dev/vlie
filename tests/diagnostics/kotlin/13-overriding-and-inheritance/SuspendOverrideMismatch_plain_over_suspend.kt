//! tests: K13010 plain-over-suspend
//! verdict: kotlinc 2.4.20 reject h=74c08b5474bccb86 SUSPEND_OVERRIDDEN_BY_NON_SUSPEND@8:27
interface Worker {
    suspend fun run()
}

abstract class SyncWorker : Worker {
    abstract override fun run()
                       // ^^^ K13010
}
