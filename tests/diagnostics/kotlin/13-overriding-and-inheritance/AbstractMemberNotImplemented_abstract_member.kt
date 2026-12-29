//! tests: K13005 abstract-member
//! verdict: kotlinc 2.4.20 reject h=dc497e445fdde882 ABSTRACT_MEMBER_NOT_IMPLEMENTED@8:1
interface Service {
    fun start()
    fun stop()
}

class PartialService : Service {
   // ^^^^^^^^^^^^^^ K13005
    override fun start() {}
}
