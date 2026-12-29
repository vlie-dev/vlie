//! tests: K13006 shared-base
//! expect: none
interface Base {
    fun describe(): String = "base"
}

interface Left : Base
interface Right : Base

class Both : Left, Right
