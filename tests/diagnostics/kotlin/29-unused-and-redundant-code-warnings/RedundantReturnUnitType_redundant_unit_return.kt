//! tests: K29005 binary-unit
//! tests: K29005 local-function
//! tests: K29005 parenthesized-unit
//! tests: K29005 qualified-unit
//! tests: K29005 alias-unit
//! tests: K29005 direct-unit
//! tests: K29005 suppressed
//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=f60e7cc91dc5a8d4 REDUNDANT_RETURN_UNIT_TYPE@20:17 REDUNDANT_RETURN_UNIT_TYPE@24:18 REDUNDANT_RETURN_UNIT_TYPE@27:24 REDUNDANT_RETURN_UNIT_TYPE@31:20 REDUNDANT_RETURN_UNIT_TYPE@34:20 REDUNDANT_RETURN_UNIT_TYPE@37:20 REDUNDANT_RETURN_UNIT_TYPE@40:25 REDUNDANT_RETURN_UNIT_TYPE@43:26 REDUNDANT_RETURN_UNIT_TYPE@46:20 REDUNDANT_RETURN_UNIT_TYPE@49:22 REDUNDANT_RETURN_UNIT_TYPE@54:18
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
