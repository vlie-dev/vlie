//! language-version: 1.3
//! expect: none
interface Api {
    companion object {
        @JvmStatic fun create(): Int = 1
        @JvmField val LIMIT = 10
    }
}
