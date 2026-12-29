//! verdict: kotlinc 2.4.20 reject h=fed4131bfe32cad4 DELEGATION_IN_INTERFACE@6:21 UNRESOLVED_REFERENCE@6:29
//! tests: K16002 interface-delegation
interface Base {
    fun f()
}

interface Derived : Base by stub //~ K06004
                 // ^^^^ K16002
