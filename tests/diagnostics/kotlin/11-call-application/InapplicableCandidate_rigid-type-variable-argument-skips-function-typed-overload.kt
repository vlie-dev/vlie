//! verdict: kotlinc 2.4.20 accept h=b1c37891fd3d1b20
//! tests: K11003 rigid-type-variable-argument-skips-function-typed-overload
//! expect: none
// An argument whose type is the caller's own type variable is a function
// value only through one of its bounds, so an unbounded `T` selects the
// overload taking a `T`, not the one taking a `() -> T`: an inline function
// calling its sibling overload is no recursion.
class Stubber
class Stubbing<T>
fun <T> Stubber.raw(x: T): Stubbing<T> = Stubbing()
inline fun <reified T> Stubber.whenever(methodCall: T): Stubbing<T> { return raw(methodCall) }
inline fun <reified T> Stubber.whenever(methodCall: () -> T): Stubbing<T> { return whenever(methodCall()) }
fun <T> plain(m: T): Int = 1
fun <T> plain(m: () -> T): Int = plain(m())
fun <T> takesFn(f: () -> T): T = f()
fun <F : () -> Int> bounded(f: F): Int = takesFn(f)
