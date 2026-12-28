//! tests: K13006 class-and-interface
//! verdict: kotlinc 2.4.20 reject h=7ceb486a0d58591a MANY_IMPL_MEMBER_NOT_IMPLEMENTED@11:1 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@14:1 NOTHING_TO_OVERRIDE@28:5 PROPERTY_TYPE_MISMATCH_ON_OVERRIDE@30:27 ABSTRACT_MEMBER_NOT_IMPLEMENTED@35:15
open class Base {
    open fun f() {}
}

interface Other {
    fun f() {}
}

class Both : Base(), Other
//    ^^^^ K13006

object Single : Base(), Other
//     ^^^^^^ K13006

open class Box<T> {
    open fun put(value: T) {}
    open val content: T? = null
}

class Strings : Box<String>() {
    override fun put(value: String) {}
    override val content: String = ""
}

class Numbers : Box<String>() {
    override fun put(value: Int) {}
    //           ^^^ K13003
    override val content: Int = 0
    //           ^^^^^^^ K13008
}

class Outer {
    companion object : Comparable<Int> {
//            ^^^^^^ K13005
    }
}
