//! tests: K06004 type-alias-member-use
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2c322e5cea78ad62
package p

interface Callback { fun call(): Int }
interface Source<T> { fun next(): T }
typealias Handler = Callback
typealias Feed<T> = Source<T>

fun use(h: Handler): Int = h.call()
fun maybe(h: Handler?): Int? = h?.call()
fun pull(f: Feed<String>): String = f.next()
fun pullOrNull(f: Feed<String>?): String? = f?.next()
