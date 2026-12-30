//! verdict: kotlinc 2.4.20 accept h=0d538c6ab0d9a6f2
//! tests: K06009 companion-member-access
//! expect: none
class Config {
    companion object {
        val default: Int = 0
    }
}

fun read(): Int = Config.default
