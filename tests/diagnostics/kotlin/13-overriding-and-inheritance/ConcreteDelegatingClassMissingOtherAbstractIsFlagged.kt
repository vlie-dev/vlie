//! tests: K13005 concrete-delegating-class-missing-abstract
//! tests: K13006 conflicting-delegates
//! verdict: kotlinc 2.4.20 reject h=4f6b9c5c7d51c03e ABSTRACT_MEMBER_NOT_IMPLEMENTED@16:1 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@19:1
interface DelegateA {
    fun fromA(): Int
}

interface DelegateB {
    fun fromA(): Int
}

interface SeparateApi {
    fun missing(): Int
}

class MissingSeparate(a: DelegateA) : DelegateA by a, SeparateApi
   // ^^^^^^^^^^^^^^^ K13005

class ConflictingDelegates(a: DelegateA, b: DelegateB) : DelegateA by a, DelegateB by b
   // ^^^^^^^^^^^^^^^^^^^^ K13006

class ResolvedDelegates(a: DelegateA, b: DelegateB) : DelegateA by a, DelegateB by b {
    override fun fromA(): Int = 0
}
