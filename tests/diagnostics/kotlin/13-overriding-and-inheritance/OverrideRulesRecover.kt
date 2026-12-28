//! tests: K13003 recovery
//! tests: K13004 recovery
//! tests: K13005 recovery
//! tests: K13006 recovery
//! tests: K13007 recovery
//! tests: K13008 recovery
//! tests: K13009 recovery
//! tests: K13010 recovery
//! tests: K13012 recovery
//! verdict: kotlinc 2.4.20 reject h=4dc3c872681a3535 ABSTRACT_MEMBER_NOT_IMPLEMENTED@26:1 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@26:1 NOTHING_TO_OVERRIDE@29:5 OVERRIDING_FINAL_MEMBER@31:5 VAR_OVERRIDDEN_BY_VAL@33:14 VAR_TYPE_MISMATCH_ON_OVERRIDE@35:24 SUSPEND_OVERRIDDEN_BY_NON_SUSPEND@37:18 SUPER_CALL_WITH_DEFAULT_PARAMETERS@41:15 RETURN_TYPE_MISMATCH_ON_OVERRIDE@47:27
// Every rule reports once, and the members after a report are still read.
open class Base {
    fun closed() {}
    open var size: Int = 0
    open var name: String = ""
    open fun count(): Int = 0
    open suspend fun load() {}
    open fun add(value: Int = 1) {}
}

interface Named {
    fun label(): String
    fun count(): Int = 1
}

class Faulty : Base(), Named {
//    ^^^^^^ K13005
//    ^^^^^^ K13006
    override fun missing() {}
//               ^^^^^^^ K13003
    override fun closed() {}
//               ^^^^^^ K13004
    override val size: Int = 0
//               ^^^^ K13009
    override var name: Int = 0
//               ^^^^ K13008
    override fun load() {}
//               ^^^^ K13010

    fun more() {
        super.add()
//            ^^^ K13012
    }
}

class Later : Base() {
    override fun count(): String = ""
//               ^^^^^ K13007
}
