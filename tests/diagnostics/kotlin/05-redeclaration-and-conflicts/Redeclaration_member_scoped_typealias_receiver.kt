//! verdict: kotlinc 2.4.20 reject h=72acd3694a4879fe REDECLARATION@5:13 REDECLARATION@6:18
class Outer {
    typealias LocalInt = Int

    val Int.unit: Long get() = 1L //~ K05001 member-scoped-typealias-receiver
    val LocalInt.unit: Long get() = 2L
              // ^^^^ K05001 member-scoped-typealias-receiver
}
