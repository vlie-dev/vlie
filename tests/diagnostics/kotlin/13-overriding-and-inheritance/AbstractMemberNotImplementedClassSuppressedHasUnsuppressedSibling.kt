//! tests: K13005 abstract-member-suppressed-by-kotlinc-class-name
//! verdict: kotlinc 2.4.20 reject h=11d137faae833d4d ABSTRACT_MEMBER_NOT_IMPLEMENTED@10:1
interface Contract {
    fun required(): Int
}

@Suppress("ABSTRACT_MEMBER_NOT_IMPLEMENTED")
class ClassSuppressed : Contract

class UnsuppressedSibling : Contract
   // ^^^^^^^^^^^^^^^^^^^ K13005
