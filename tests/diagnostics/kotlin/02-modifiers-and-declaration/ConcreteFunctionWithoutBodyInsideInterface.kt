//! varies: the function stands in a class or a body that an interface encloses
//! verdict: kotlinc 2.4.20 reject h=94462db6caabf042 NON_ABSTRACT_FUNCTION_WITH_NO_BODY@8:20 NON_ABSTRACT_FUNCTION_WITH_NO_BODY@10:21 NON_ABSTRACT_FUNCTION_WITH_NO_BODY@12:28 NON_MEMBER_FUNCTION_NO_BODY@14:22 NON_ABSTRACT_FUNCTION_WITH_NO_BODY@24:5
// Only a direct member of an interface may leave out its body. A class, an
// object or a function inside the interface has the rules of its own kind.
interface Outer {
    fun member()

    class Nested { fun inClass() } //~ K02024 missing-member-body

    object Single { fun inObject() } //~ K02024 missing-member-body

    enum class Kind { ONE; fun inEnum() } //~ K02024 missing-member-body

    fun withBody() { fun local() } //~ K02024 missing-local-body

    interface Inner { fun innerMember() }

    abstract class Partial { abstract fun declared() }
}

class Holder {
    interface Part { fun partMember() }

    fun inHolder()
} //~ K02024 missing-member-body
