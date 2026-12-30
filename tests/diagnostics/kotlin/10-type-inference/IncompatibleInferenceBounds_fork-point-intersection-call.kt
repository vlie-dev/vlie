//! tests: K10004 fork-point-intersection-call
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9b34861befe79c98
// A smart-cast intersection `A<T> & B` forks on `A<F>`: each call commits
// whichever branch is consistent with its second argument.
interface A<E>
interface B : A<Int>

fun <F> baz(a: A<F>, f: F) {}

fun <T> useFork(a: A<T>, w: T) {
    if (a is B) {
        baz(a, 1)
        baz(a, w)
    }
}
