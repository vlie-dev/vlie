//! tests: K13003 unresolved-supertype
//! tests: K13004 unresolved-supertype
//! tests: K13005 unresolved-supertype
//! tests: K13006 unresolved-supertype
//! tests: K13007 unresolved-supertype
//! tests: K13008 unresolved-supertype
//! tests: K13009 unresolved-supertype
//! tests: K13010 unresolved-supertype
//! tests: K13012 unresolved-supertype
//! verdict: kotlinc 2.4.20 reject h=792b656e44a70e88 UNRESOLVED_REFERENCE@11:14 UNRESOLVED_REFERENCE@16:18 UNRESOLVED_REFERENCE@16:24
class Lost : Missing() {
//           ^^^^^^^ K06001
    override fun f(value: Int): String = ""
    override val size: Int = 0
    override suspend fun load() {}
    fun call() = super.f(0)
//               ^^^^^^^^^^ K06004
}
