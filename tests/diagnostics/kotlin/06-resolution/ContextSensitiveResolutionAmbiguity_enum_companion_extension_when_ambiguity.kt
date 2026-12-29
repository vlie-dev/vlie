//! verdict: kotlinc 2.4.20 reject h=6612edcf88968c79 INCOMPATIBLE_TYPES@11:13 CONTEXT_SENSITIVE_RESOLUTION_AMBIGUITY@23:13 INCOMPATIBLE_ENUM_COMPARISON_ERROR@23:13
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 enum-companion-extension-when-ambiguity
enum class Lang {
    AUTO, UNKNOWN;

    companion object {
        val AUTO: Int = 1

        fun Lang.orUnknown(): Lang = when (this) {
            AUTO -> UNKNOWN
         // ^ K06016
            else -> this
        }
    }
}

enum class Other {
    AUTO;

    companion object {
        fun Lang.fromOther(): Lang = when (this) {
            AUTO -> Lang.UNKNOWN
         // ^ K06016
            else -> this
        }
    }
}
