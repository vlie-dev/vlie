//! verdict: kotlinc 2.4.20 accept h=b203354d43260c80
//! expect: none
enum class Lang {
    AUTO, UNKNOWN;

    companion object {
        fun Lang.orUnknown(): Lang = when (this) {
            AUTO -> UNKNOWN
            else -> this
        }
    }
}
