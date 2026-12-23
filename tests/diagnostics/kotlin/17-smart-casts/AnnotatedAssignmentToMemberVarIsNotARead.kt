//! expect: none
// An annotated assignment target is still a write, so no smart cast applies.
class Label {
    var label: String? = null

    fun reset() {
        if (label != null) {
            @Suppress("UNUSED_VALUE") label = null
        }
    }
}
