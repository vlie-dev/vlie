//! verdict: kotlinc 2.4.20 reject h=abe3fb55ed209e43 DELEGATION_IN_INTERFACE@6:24 UNRESOLVED_REFERENCE@6:32
interface Repo {
    fun get()
}

interface CachedRepo : Repo by backing //~ K06004
                    // ^^^^ K16002
