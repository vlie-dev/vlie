import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.Uuid

fun takeString(s: String) {}

@OptIn(ExperimentalUuidApi::class)
fun g() = takeString(Uuid.Companion.SIZE_BYTES)
       // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K11003 metadata-only-property-of-other-type
