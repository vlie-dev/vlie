//! verdict: kotlinc 2.4.20 accept h=3bafdeffde103b57
//! expect: none
// `KMutableProperty0` is invariant, so the type of the referenced property
// leaves one applicable `delegate` for each receiver.
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KMutableProperty0

sealed class Optional<out T> {
    class Missing<out T> : Optional<T>()
}

class OptionalInt

fun <V : Any> KMutableProperty0<Optional<V>>.delegate(): ReadWriteProperty<Any?, V?> = TODO()

@JvmName("nullableDelegate")
fun <V : Any> KMutableProperty0<Optional<V?>>.delegate(): ReadWriteProperty<Any?, V?> = TODO()

@JvmName("intDelegate")
fun KMutableProperty0<OptionalInt>.delegate(): ReadWriteProperty<Any?, Int?> = TODO()

@JvmName("nullableIntDelegate")
fun KMutableProperty0<OptionalInt?>.delegate(): ReadWriteProperty<Any?, Int?> = TODO()

class State {
    var name: Optional<String> = Optional.Missing()
}

class Builder(source: State) {
    private var _query: Optional<String> = Optional.Missing()
    var query: String? by ::_query.delegate()

    private var _state: Optional<String?> = Optional.Missing()
    var state: String? by ::_state.delegate()

    private var _limit: OptionalInt = OptionalInt()
    var limit: Int? by ::_limit.delegate()

    private var _max: OptionalInt? = null
    var max: Int? by ::_max.delegate()

    var name: String? by source::name.delegate()
}
