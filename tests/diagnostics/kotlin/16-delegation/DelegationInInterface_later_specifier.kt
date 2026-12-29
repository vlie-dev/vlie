//! verdict: kotlinc 2.4.20 reject h=816f08d4f0e01a0b DELEGATION_IN_INTERFACE@10:18 UNRESOLVED_REFERENCE@10:23
//! tests: K16002 later-specifier
interface A {
    fun a()
}

interface B {
    fun b()
}

interface C : A, B by d //~ K06004
              // ^ K16002
