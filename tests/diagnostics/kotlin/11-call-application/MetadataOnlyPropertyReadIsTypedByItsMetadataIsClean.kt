//! expect: none
import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.Uuid

fun takeInt(n: Int) {}

@OptIn(ExperimentalUuidApi::class)
fun g() = takeInt(Uuid.Companion.SIZE_BYTES)
