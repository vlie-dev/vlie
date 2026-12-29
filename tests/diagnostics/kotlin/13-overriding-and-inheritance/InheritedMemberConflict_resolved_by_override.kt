//! tests: K13006 resolved-by-override
//! expect: none
interface Left {
    fun describe(): String = "left"
}

interface Right {
    fun describe(): String = "right"
}

class Both : Left, Right {
    override fun describe(): String = "both"
}
