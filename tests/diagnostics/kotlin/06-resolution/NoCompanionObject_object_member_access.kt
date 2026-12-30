//! verdict: kotlinc 2.4.20 accept h=7a5b642cd919ff07
//! tests: K06009 object-member-access
//! expect: none
object Settings {
    val timeout: Int = 30
}

fun read(): Int = Settings.timeout
