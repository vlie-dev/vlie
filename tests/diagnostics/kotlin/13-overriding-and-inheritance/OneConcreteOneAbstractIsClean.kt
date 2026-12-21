//! expect: none
interface Left {
    fun describe(): String = "left"
}

interface Right {
    fun describe(): String
}

class Both : Left, Right
