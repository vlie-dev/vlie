interface Service {
    fun start()
    fun stop()
}

class PartialService : Service {
   // ^^^^^^^^^^^^^^ K13005
    override fun start() {}
}
