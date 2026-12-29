//! verdict: kotlinc 2.4.20 accept h=2c9536b988beaa4c
//! language-version: 2.4
//! expect: none
package sample

typealias Result = String
open class Base<T>(val value: T)

typealias AliasBase = Base<String>

class Outer<Result, AliasBase> {
    typealias Local = Result
    fun length(x: Local): Int = x.length

    inner class Child(value: Result) : Base<Result>(value)
    fun read(child: Child): Result = child.value

    class Nested(value: Result) : Base<Result>(value) {
        fun length(): Int = value.length
    }
    class ThroughAlias(value: String) : AliasBase(value) {
        fun length(): Int = value.length
    }
    class StaticBoundary {
        inner class Deep(value: Result) : Base<Result>(value) {
            fun length(): Int = value.length
        }
    }
    object Single {
        fun length(x: Result): Int = x.length
    }
}

class Shadow {
    class Result(val code: Int)
    typealias Local = Result
    fun read(result: Local): Int = result.code
}
