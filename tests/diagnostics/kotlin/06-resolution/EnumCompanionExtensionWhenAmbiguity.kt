//! verdict: kotlinc 2.4.20 reject h=b1c71c28815b5a06 INCOMPATIBLE_TYPES@9:13 INCOMPATIBLE_ENUM_COMPARISON_ERROR@21:13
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
