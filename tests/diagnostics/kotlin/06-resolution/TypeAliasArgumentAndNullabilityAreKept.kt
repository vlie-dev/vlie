//! verdict: kotlinc 2.4.20 reject h=f59cfbbedbdb1b28 INITIALIZER_TYPE_MISMATCH@10:16 UNSAFE_CALL@13:40 UNSAFE_CALL@15:47
package p

interface Callback { fun call(): Int }
interface Source<T> { fun next(): T }
typealias Handler = Callback
typealias Feed<T> = Source<T>

fun argument(f: Feed<String>) {
    val x: Int = f.next()
//               ^^^^^^^^ K08001 type-mismatch
}
fun nullableAlias(h: Handler?): Int = h.call()
//                                    ^ K12004 unsafe-call
fun nullableFeed(f: Feed<String>?): String = f.next()
//                                           ^ K12004 unsafe-call
