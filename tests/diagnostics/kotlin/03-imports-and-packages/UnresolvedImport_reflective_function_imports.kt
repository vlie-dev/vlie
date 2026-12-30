//! verdict: kotlinc 2.4.20 accept h=a107dc5ce5b86cd2
//! tests: K03001 reflective-function-imports
//! expect: none
import kotlin.reflect.KFunction1
import kotlin.reflect.KSuspendFunction1

fun k(f: KFunction1<Int, Boolean>) = f(1)
fun invokeExplicitly(f: KFunction1<Int, Boolean>): Boolean = f.invoke(1)
suspend fun kSuspend(f: KSuspendFunction1<Int, Boolean>): Boolean = f(1)

fun positive(value: Int): Boolean = value > 0
val reference: KFunction1<Int, Boolean> = ::positive

suspend fun suspendPositive(value: Int): Boolean = value > 0
val suspendReference: KSuspendFunction1<Int, Boolean> = ::suspendPositive
