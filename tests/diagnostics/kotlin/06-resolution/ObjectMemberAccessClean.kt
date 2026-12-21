//! expect: none
object Settings {
    val timeout: Int = 30
}

fun read(): Int = Settings.timeout
