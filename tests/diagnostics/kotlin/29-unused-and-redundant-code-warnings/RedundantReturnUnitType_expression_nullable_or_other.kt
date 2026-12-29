//! options: -Wextra
//! tests: K29005 expression-nullable-or-other
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e4ec1056e72f16cc
@Target(AnnotationTarget.TYPE)
annotation class Tag

typealias MaybeDone = Unit?
typealias Count = Int

fun call() {}

class Worker {
    fun expressionBody(): Unit = call()

    fun implicit() {
    }

    fun nullable(): Unit? {
        return null
    }

    fun nullableAlias(): MaybeDone {
        return null
    }

    fun other(): Int {
        return 1
    }

    fun otherAlias(): Count {
        return 1
    }

    fun annotated(): @Tag Unit {
    }

    fun anonymous() {
        val f = fun(): Unit {
        }
        f()
    }

    fun <Unit> typeParameter(value: Unit): Unit {
        return value
    }

    class Done

    fun shadowedByNestedClass(): Done {
        return Done()
    }
}

typealias Done = Unit
