//! options: -Xreturn-value-checker=check
class Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

val _ by Cell()
//~^ K16013 script-property
