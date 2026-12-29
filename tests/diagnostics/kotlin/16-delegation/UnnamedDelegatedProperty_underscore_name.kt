//! tests: K16013 underscore-name
//! options: -Xreturn-value-checker=check
class Cell

fun use() {
    val _ by Cell()
//~^ K16013
//~^^ K16006
}
