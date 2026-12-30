//! verdict: kotlinc 2.5.0 reject h=fed4131bfe32cad4 DELEGATION_IN_INTERFACE@7:21 UNRESOLVED_REFERENCE@7:29
//! tests: K16002 interface-delegation
interface Base {
    fun f()
}

interface Derived : Base by stub //~ K06004
                 // ^^^^ K16002
