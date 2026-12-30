//! verdict: kotlinc 2.4.20 reject h=4c503c30afe056d0 ARGUMENT_TYPE_MISMATCH@9:22
//! tests: K11003 metadata-only-property-of-other-type
import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.Uuid

fun takeString(s: String) {}

@OptIn(ExperimentalUuidApi::class)
fun g() = takeString(Uuid.Companion.SIZE_BYTES)
       // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K11003 metadata-only-property-of-other-type
