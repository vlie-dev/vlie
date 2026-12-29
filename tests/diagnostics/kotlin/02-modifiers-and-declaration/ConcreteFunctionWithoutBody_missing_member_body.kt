//! verdict: kotlinc 2.4.20 reject h=4a921d8c68e80729 NON_ABSTRACT_FUNCTION_WITH_NO_BODY@5:5
class Concrete {
    fun withBlock(): Int { return 1 }
    fun withExpression(): Int = 1
    fun missingMemberBody(): Int
} //~ K02024 missing-member-body
