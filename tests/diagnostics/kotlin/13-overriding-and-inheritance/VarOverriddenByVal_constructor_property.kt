//! tests: K13009 constructor-property
//! verdict: kotlinc 2.4.20 reject h=57729d7dd374d131 VAR_OVERRIDDEN_BY_VAL@8:23 PROPERTY_TYPE_MISMATCH_ON_OVERRIDE@11:60 NOTHING_TO_OVERRIDE@14:15 ABSTRACT_MEMBER_NOT_IMPLEMENTED@17:1
interface Named {
    var name: String
    val id: Int
}

class Frozen(override val name: String, override val id: Int) : Named
//                        ^^^^ K13009

class Mistyped(override var name: String, override val id: Long) : Named
//                                                     ^^ K13008

class Missing(override val label: String)
//                         ^^^^^ K13003

object Singleton : Named {
//     ^^^^^^^^^ K13005
    override var name: String = ""
}
