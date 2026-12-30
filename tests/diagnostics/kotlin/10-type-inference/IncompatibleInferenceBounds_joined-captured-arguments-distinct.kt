//! verdict: kotlinc 2.4.20 reject h=705077e4a5200928 ARGUMENT_TYPE_MISMATCH@9:32
class OpenBox<E>(val value: E)
class PairBox<A, B>(val first: A, val second: B)

fun <T, N> tagged(b: OpenBox<T>, n: N): PairBox<OpenBox<T>, N> = PairBox(b, n)
fun <U, V> sameTagged(x: PairBox<OpenBox<U>, V>, y: PairBox<OpenBox<U>, V>, v: V) {}

fun test(ob1: OpenBox<*>, ob2: OpenBox<*>) {
    sameTagged(tagged(ob1, 1), tagged(ob2, 1), 1L)
 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K10004 joined-captured-arguments-distinct
}
