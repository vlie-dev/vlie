//! tests: K06004 enum-lambda-receiver-does-not-expose-entries
//! verdict: kotlinc 2.4.20 accept h=64d6f776fd2bb4c2
//! expect: none
package p

import p.Lang.AUTO

enum class Lang {
    AUTO, UNKNOWN
}

enum class Other {
    AUTO
}

fun chooseInLambda(lang: Lang, other: Other): Lang = with(other) {
    val selected: Lang = AUTO
    val qualified: Other = Other.AUTO
    when (lang) {
        AUTO -> selected
        else -> {
            val unused: Other = qualified
            lang
        }
    }
}

fun chooseInLocalExtension(lang: Lang, other: Other): Lang {
    class Local {
        fun Other.pick(): Lang {
            val selected: Lang = AUTO
            return when (lang) {
                AUTO -> selected
                else -> lang
            }
        }
    }
    return with(Local()) { other.pick() }
}
