//! expect: none
//! tests: K12004 guard-on-stable-property
class Stable(val p: String?) {
    fun whenNoSubject(): Int = when {
        p == null -> 0
        else -> p.length
    }

    fun whenSubject(): Int = when (p) {
        null -> 0
        else -> p.length
    }

    fun requireGuard(): Int {
        require(p != null)
        return p.length
    }

    fun checkGuard(): Int {
        check(p != null)
        return p.length
    }

    fun elvisReturn(): Int {
        p ?: return 0
        return p.length
    }
}
