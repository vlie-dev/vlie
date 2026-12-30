//! tests: K13005 abstract-delegating-base-extra-abstract
//! verdict: kotlinc 2.4.20 reject h=7a7820de81e5fafb ABSTRACT_CLASS_MEMBER_NOT_IMPLEMENTED@13:1
interface DelegateApi {
    fun delegated(): Int
}

abstract class DelegatingWithExtra(
    private val delegate: DelegateApi,
) : DelegateApi by delegate {
    abstract fun extra(): Int
}

class MissingExtra(delegate: DelegateApi) : DelegatingWithExtra(delegate)
   // ^^^^^^^^^^^^ K13005
