//! varies: the function stands in an `abstract` or a `sealed` class
//! verdict: kotlinc 2.4.20 reject h=79449f1ae0bf0a08 NON_ABSTRACT_FUNCTION_WITH_NO_BODY@9:27 NON_ABSTRACT_FUNCTION_WITH_NO_BODY@10:28 NON_ABSTRACT_FUNCTION_WITH_NO_BODY@11:23
// Only an `abstract` or an `external` member may leave out its body. Its class
// being abstract changes nothing.
abstract class Partial {
    abstract fun declared()
    external fun native()
}
abstract class Concrete { fun member() } //~ K02024 missing-member-body
abstract class Open { open fun member() } //~ K02024 missing-member-body
sealed class Sealed { fun member() } //~ K02024 missing-member-body
