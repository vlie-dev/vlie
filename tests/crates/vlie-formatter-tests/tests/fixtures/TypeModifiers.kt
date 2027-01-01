typealias A1 = @A() (T)

typealias A2 = @A (T) -> S

typealias A3 = (@A (T) -> S)

typealias A4 = @[A] (@[B] (T.() -> S).() -> S)

typealias A5 = @A @B suspend () -> Unit

val x: @A(1) (T) -> S = y

fun f(x: @A(1) (T), y: suspend (() -> Unit), z: suspend () -> Unit): @A (T) -> S = y

@A
@B
val x: @A @B (T) -> S = y
