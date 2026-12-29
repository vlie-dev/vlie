//! tests: K13006 two-interfaces
//! verdict: kotlinc 2.4.20 reject h=7383f487144a99c2 MANY_INTERFACES_MEMBER_NOT_IMPLEMENTED@11:1
interface Left {
    fun describe(): String = "left"
}

interface Right {
    fun describe(): String
}

class Both : Left, Right
//    ^^^^ K13006
