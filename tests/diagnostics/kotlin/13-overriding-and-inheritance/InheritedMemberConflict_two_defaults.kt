//! tests: K13006 two-defaults
interface Left {
    fun describe(): String = "left"
}

interface Right {
    fun describe(): String = "right"
}

class Both : Left, Right
   // ^^^^ K13006
