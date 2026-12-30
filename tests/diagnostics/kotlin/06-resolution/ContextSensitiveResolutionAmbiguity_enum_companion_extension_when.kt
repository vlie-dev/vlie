//! verdict: kotlinc 2.5.0 accept h=614682027fec5527
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 enum-companion-extension-when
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
