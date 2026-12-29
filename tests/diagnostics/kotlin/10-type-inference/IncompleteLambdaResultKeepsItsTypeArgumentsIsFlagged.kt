//! varies: the lambda's result is a generic call that the enclosing call completes.
//! verdict: kotlinc 2.4.20 reject h=63ad78d4c9de4a0b INITIALIZER_TYPE_MISMATCH@13:19 INITIALIZER_TYPE_MISMATCH@16:20
class Box<T>(val value: T)

fun <T> box(value: T): Box<T> = Box(value)

fun <R> compute(block: () -> R): R = block()

fun constructed(value: Int) = compute { Box(value) }

fun called(value: Int) = compute { box(value) }

val first: String = constructed(1)
//                  ^^^^^^^^^^^^^^ K08001

val second: String = called(1)
//                   ^^^^^^^^^ K08001

val third: Box<Int> = called(1)
