class Concrete {
    fun withBlock(): Int { return 1 }
    fun withExpression(): Int = 1
    fun missingMemberBody(): Int
} //~ K02024 missing-member-body

abstract class Abstract {
    abstract fun withoutBody(): Int
}

interface Contract {
    fun withoutBody(): Int
}

fun missingTopLevelBody(): Int; //~ K02024 missing-top-level-body
external fun platformFunction(): Int
