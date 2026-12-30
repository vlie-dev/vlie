//! verdict: kotlinc 2.4.20 accept h=3f0ba7b3d51db0e3
//! tests: K10001 implicit-result-overloaded-function-receivers
//! expect: none
// ===== file: model/Types.kt =====
package model
class Input
class First
class Second
typealias FirstHandler = (Input) -> First
typealias SecondHandler = (Input) -> Second
fun interface FirstFilter : (FirstHandler) -> FirstHandler
fun interface SecondFilter : (SecondHandler) -> SecondHandler
class FirstRoute : FirstHandler {
    override fun invoke(input: Input): First = First()
    fun filtered(filter: FirstFilter): FirstHandler = filter(this)
}
class SecondRoute : SecondHandler {
    override fun invoke(input: Input): Second = Second()
    fun filtered(filter: SecondFilter): SecondHandler = filter(this)
}
class Router(val first: FirstHandler?, val second: SecondHandler?)
fun interface RouterFilter : (Router) -> Router
object Filters
fun Filters.first(onError: (Throwable) -> First) = FirstFilter { next ->
    { try { next(it) } catch (e: Throwable) { onError(e) } }
}
fun Filters.second(onError: (Throwable) -> Second) = SecondFilter { next ->
    { try { next(it) } catch (e: Throwable) { onError(e) } }
}
// ===== file: model/Compose.kt =====
package model
fun FirstFilter.attach(next: FirstHandler) = when (next) {
    is FirstRoute -> next.filtered(this)
    else -> this(next)
}
fun SecondFilter.attach(next: SecondHandler) = when (next) {
    is SecondRoute -> next.filtered(this)
    else -> this(next)
}
// ===== file: client/Use.kt =====
package client
import model.*
fun routes(onFirst: (Throwable) -> First, onSecond: (Throwable) -> Second) = RouterFilter { next ->
    Router(
        next.first?.let { Filters.first(onFirst).attach(it) },
        next.second?.let { Filters.second(onSecond).attach(it) }
    )
}
