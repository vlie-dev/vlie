//! verdict: kotlinc 2.4.20 accept h=614682027fec5527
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
