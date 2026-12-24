//! options: -Wextra
@Target(AnnotationTarget.TYPE)
annotation class Tag

typealias Done = Unit
typealias AlsoDone = Done
typealias Generic<T> = Unit
typealias TaggedDone = @Tag Unit
typealias Wrapped = (Unit)

interface Service {
    fun stop(): Unit //~ K29005 redundant-unit-return
}

class Worker {
    fun block(): Unit { //~ K29005 redundant-unit-return
    }

    fun returnsUnit(): Unit { //~ K29005 redundant-unit-return
        return Unit
    }

    fun aliased(): Done { //~ K29005 redundant-unit-return
    }

    fun chained(): AlsoDone { //~ K29005 redundant-unit-return
    }

    fun generic(): Generic<Int> { //~ K29005 redundant-unit-return
    }

    fun taggedTarget(): TaggedDone { //~ K29005 redundant-unit-return
    }

    fun parenthesized(): (Unit) { //~ K29005 redundant-unit-return
    }

    fun wrapped(): Wrapped { //~ K29005 redundant-unit-return
    }

    fun qualified(): kotlin.Unit { //~ K29005 redundant-unit-return
    }
}

fun local() {
    fun inner(): Unit { //~ K29005 redundant-unit-return
    }
    inner()
}

@Suppress("REDUNDANT_RETURN_UNIT_TYPE")
fun suppressed(): Unit {
}
