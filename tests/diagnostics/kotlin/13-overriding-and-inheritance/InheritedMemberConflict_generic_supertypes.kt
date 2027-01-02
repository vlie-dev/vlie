//! tests: K13006 class-gives-type-argument
//! tests: K13006 interface-gives-type-argument
//! verdict: kotlinc 2.5.0 reject h=640dde643c7c7f52 MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED@18:1 MANY_IMPL_MEMBER_NOT_IMPLEMENTED@21:1
interface Source<T> {
    fun take(value: T)
}

interface Sink<T> {
    fun take(value: T) {}
}

interface OtherSink<T> {
    fun take(value: T) {}
}

class Settled : Source<String>, Sink<String>

interface Open : Source<String>, Sink<String>
       // ^^^^ K13006 interface-gives-type-argument

class Twice : Sink<String>, OtherSink<String>
   // ^^^^^ K13006
