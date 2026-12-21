interface Repo {
    fun get()
}

interface CachedRepo : Repo by backing
                    // ^^^^ K16002
