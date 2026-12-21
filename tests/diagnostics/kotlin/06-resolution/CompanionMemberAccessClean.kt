//! expect: none
class Config {
    companion object {
        val default: Int = 0
    }
}

fun read(): Int = Config.default
