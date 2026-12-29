//! verdict: kotlinc 2.4.20 accept h=e96fdb83f17e545a
//! tests: K06006 qualified-nested-class-constructor-calls
//! expect: none
sealed class Result {
    object Match : Result()
    class Mismatch(val description: String) : Result()
}

open class Outer {
    class Nested(val n: Int)
    class Generic<T>(val value: T)
}

fun mismatch(): Result = Result.Mismatch("was: null")

fun nested(): Int = Outer.Nested(1).n

fun generic(): Int = Outer.Generic("x").value.length

interface Matcher {
    fun invoke(actual: Int): Result

    class Negation(private val negated: Matcher) : Matcher {
        override fun invoke(actual: Int): Result =
            when (negated.invoke(actual)) {
                Result.Match -> Result.Mismatch("matched")
                is Result.Mismatch -> Result.Match
            }
    }
}

sealed class Rs<out T> {
    data class Success<T>(val value: T) : Rs<T>()
}

fun inferredFromArgument(): String {
    val success = Rs.Success("a")
    val value: String = success.value
    return value
}

fun destructured(n: Int): Int = Rs.Success(n).component1()

fun explicitTypeArgument(): String = Rs.Success<String>("b").value

fun javaNested(): String = java.util.AbstractMap.SimpleEntry("a", 1).key

fun packageQualified(): java.util.UUID = java.util.UUID(1L, 2L)

class Callable {
    object Obj {
        operator fun invoke(a: Int): String = "$a"
    }

    class WithInvoke {
        companion object {
            operator fun invoke(): Int = 0
        }
    }

    abstract class Abstract {
        companion object {
            operator fun invoke(x: Int): Int = x
        }
    }

    class Both(val x: Int) {
        companion object {
            operator fun invoke(s: String): Int = s.length
        }
    }
}

fun objectInvoke(): String = Callable.Obj(1)

fun abstractCompanionInvoke(): Int = Callable.Abstract(1)

fun companionInvokeTakesWhatNoConstructorTakes(): Int = Callable.Both("s")

fun constructorTakesItsArguments(): Callable.Both = Callable.Both(1)

fun packageQualifiedStaticCall(): java.util.UUID? = java.util.UUID.randomUUID()

fun shadowingParameter(java: String): Int = java.length
