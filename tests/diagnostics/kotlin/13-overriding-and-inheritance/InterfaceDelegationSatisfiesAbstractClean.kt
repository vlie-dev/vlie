//! expect: none
interface Repository {
    fun load(): String
    fun save(value: String)
}

class CachingRepository(delegate: Repository) : Repository by delegate
