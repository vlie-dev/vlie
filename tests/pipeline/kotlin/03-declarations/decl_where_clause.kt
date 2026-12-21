// `where` clause with nullable upper bounds and nested declarations

interface Inv<T>
interface Box1<T> where T : CharSequence?, T : Number
interface Box2<T> where T : Number?, T : CharSequence

abstract class Multi<A, B, C>
        where A : Number?,
              B : Inv<A>?,
              C : Inv<C?>?

sealed interface Step<INTERPRETER>
        where INTERPRETER : Any

abstract class Outer<T> where T : Any {
    sealed interface Inner<I> where I : Any
    fun <R> method(): R where R : Any = TODO()
}

interface Some<T : Any> where T : Some<T>
