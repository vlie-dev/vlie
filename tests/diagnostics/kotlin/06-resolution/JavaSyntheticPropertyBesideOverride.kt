//! verdict: kotlinc 2.4.20 reject h=2522319e2eb90d71 FUNCTION_CALL_EXPECTED@75:24 NO_VALUE_FOR_PARAMETER@75:24 UNRESOLVED_REFERENCE@75:31
// ===== file: p/Base.java =====
package p;

import java.util.ArrayList;
import java.util.List;

public class Base {
    public List<String> getRoutes() { return new ArrayList<>(); }
    public Base routes(Runnable body) { body.run(); return this; }
}
// ===== file: p/Use.kt =====
package p

open class Sub : Base() {
    @Suppress("K46001")
    override fun routes(body: Runnable): Base = super.routes(body)

    @Suppress("K46001")
    fun added(): List<String> {
        val from = routes.size
        val end = routes.size
        this.routes.size
        return routes.subList(from, end)
    }

    fun call(): Base? = routes(Runnable {})

    @Suppress("K46001")
    fun localFunction(): Int {
        fun routes(body: Runnable) { body.run() }
        return routes.size
    }

    fun capturedFunction(): Int {
        fun routes(body: Runnable) { body.run() }
        class Local {
            @Suppress("K46001")
            fun read(): Int = routes.size
        }
        return Local().read()
    }

    fun local(): Int {
        val routes = 1
        return routes + 1
    }
}

class OwnProperty : Base() {
    val routes: Int = 1
    fun count(): Int = routes + 1
}

open class Methods {
    fun routes(body: Runnable) = body.run()
}

class Outer {
    val routes: Int = 1
    fun Methods.readOuter(): Int = routes + 1
    fun localFunction(): Int {
        fun routes(body: Runnable) { body.run() }
        return routes + 1
    }

    val payload: String? = "value"
    fun guardedRead(): Int {
        fun payload(value: Int): Int = value
        return if (payload != null) payload.length else 0
    }
}

class NearMiss : Methods() {
    fun count(): Int = routes.size
//~^ K06004
}
