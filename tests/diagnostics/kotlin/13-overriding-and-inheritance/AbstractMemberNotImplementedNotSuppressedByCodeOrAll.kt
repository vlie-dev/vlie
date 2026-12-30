//! tests: K13005 abstract-member-not-suppressed-by-code-or-all
//! verdict: kotlinc 2.4.20 reject h=87c177acd31b6900 ABSTRACT_MEMBER_NOT_IMPLEMENTED@8:1 ABSTRACT_MEMBER_NOT_IMPLEMENTED@12:1
interface Contract {
    fun required(): Int
}

@Suppress("K13005")
class ByCode : Contract
   // ^^^^^^ K13005

@Suppress("all")
class ByAll : Contract
   // ^^^^^ K13005
