//! verdict: kotlinc 2.4.20 accept h=79d8546942e6ea77
//! tests: K11003 metadata-only-property-read-is-typed-by-its-metadata
//! expect: none
import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.Uuid

fun takeInt(n: Int) {}

@OptIn(ExperimentalUuidApi::class)
fun g() = takeInt(Uuid.Companion.SIZE_BYTES)
