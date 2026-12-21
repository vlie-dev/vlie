//! expect: none
interface Service {
    fun start()
    fun stop()
}

class FullService : Service {
    override fun start() {}
    override fun stop() {}
}
