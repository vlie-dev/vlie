//! language-version: 2.2
//! kotlin-compiler: 2.2.21
//! options: -Xcontext-sensitive-resolution
//! expect: none
//! verdict: kotlinc 2.2.21 accept h=3e1039e255342c9a
enum class Answer { YES, NO }

// An ordinary value whose type isn't the subject's competes with the entry.
class Reader(val YES: Any) {
    fun read(answer: Answer): Int = when (answer) {
        YES -> 1
        else -> 0
    }
}
